//! Acesso à pasta de saves de um jogo, independente de como ele é obtido.
//!
//! `AcessoAosSaves` é o ponto de troca. Hoje só existe `PastaLocal`, que roda
//! dentro do processo do Shizuku (uid shell) e nos testes do PC. Um cliente ADB
//! em Rust implementaria o mesmo trait sem mudar o resto do núcleo.
//!
//! Os saves são reais. Por isso o trait só aceita `NomeDeTeste`, que não pode
//! ser construído com outro nome, e nenhuma operação sobrescreve arquivos.

use std::fmt;
use std::fs::File;
use std::io::{self, Read, Write};
use std::os::fd::OwnedFd;
use std::path::Path;

use heimdall_tipos::Passo;
use rustix::fs::{AtFlags, CWD, Mode, OFlags, fstat, openat, renameat, statat, unlinkat};
use rustix::io::Errno;
use sha2::{Digest, Sha256};

use crate::{Gerador, hex};

const PREFIXO: &str = "heimdall-spike-";
const SUFIXO: &str = ".tmp";
const PASTA_TERRARIA: &str = "/sdcard/Android/data/com.and.games505.TerrariaPaid";
const TAMANHO: usize = 256 * 1024;

/// `heimdall-spike-*.tmp`, sem separador de caminho.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NomeDeTeste(String);

impl NomeDeTeste {
    pub fn novo(nome: &str) -> Result<Self, NomeRecusado> {
        nome.strip_prefix(PREFIXO)
            .and_then(|resto| resto.strip_suffix(SUFIXO))
            .filter(|meio| (1..=40).contains(&meio.len()))
            .filter(|meio| {
                meio.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
            })
            .map(|_| Self(nome.to_owned()))
            .ok_or(NomeRecusado)
    }

    pub fn como_str(&self) -> &str {
        &self.0
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NomeRecusado;

impl fmt::Display for NomeRecusado {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str("nome recusado: só heimdall-spike-*.tmp")
    }
}

impl std::error::Error for NomeRecusado {}

#[derive(Clone, Copy, Debug)]
pub struct DonoEModo {
    pub uid: u32,
    pub gid: u32,
    pub modo: u32,
}

/// Operações dentro da pasta de um jogo.
pub trait AcessoAosSaves {
    /// Falha com `AlreadyExists` se o arquivo existir. Retorna depois de os
    /// dados estarem no disco.
    fn criar(&self, nome: &NomeDeTeste, dados: &[u8]) -> io::Result<DonoEModo>;
    fn ler(&self, nome: &NomeDeTeste) -> io::Result<Vec<u8>>;
    /// Falha com `AlreadyExists` se o destino existir.
    fn renomear(&self, de: &NomeDeTeste, para: &NomeDeTeste) -> io::Result<()>;
    fn apagar(&self, nome: &NomeDeTeste) -> io::Result<()>;
}

/// Única entrada privilegiada: recusa o nome antes de abrir a pasta do jogo.
pub fn ciclo_terraria(nome: &str) -> Passo {
    let mut passo = Passo::novo("Arquivo na pasta do Terraria");
    let nome = match NomeDeTeste::novo(nome) {
        Ok(nome) => nome,
        Err(e) => {
            passo.pulado = true;
            return passo.falhar(e.to_string());
        }
    };
    match PastaLocal::abrir(Path::new(PASTA_TERRARIA)) {
        Ok(pasta) => ciclo(passo, &pasta, nome, TAMANHO),
        Err(e) => passo.falhar(format!("Não abriu a pasta: {e}")),
    }
}

/// Pede nomes proibidos à entrada privilegiada e confere as recusas.
pub fn testar_recusas() -> Passo {
    let mut passo = Passo::novo("Recusa de outros caminhos");
    for nome in PROIBIDOS {
        let r = ciclo_terraria(nome);
        let recusado = r.pulado && !r.ok && r.etapas.is_empty();
        let detalhe = if recusado { "recusado" } else { "ACEITO" };
        passo.etapa(&format!("{nome:?}"), recusado, detalhe);
    }
    let recusados = passo.etapas.iter().filter(|e| e.ok).count();
    passo.concluir(format!("{recusados} de {} recusados", PROIBIDOS.len()))
}

const PROIBIDOS: &[&str] = &[
    "Players/heimdall-spike-a.tmp",
    "../heimdall-spike-a.tmp",
    "/sdcard/heimdall-spike-a.tmp",
    "heimdall-spike-../a.tmp",
    "heimdall-spike-a.plr",
    "heimdall-spike-a\0.tmp",
    "heimdall-spike-.tmp",
    "mundo.wld",
    "",
];

/// Cria, lê, confere o hash, renomeia e apaga um arquivo de teste.
pub fn ciclo(
    mut passo: Passo,
    acesso: &dyn AcessoAosSaves,
    nome: NomeDeTeste,
    tamanho: usize,
) -> Passo {
    let base = nome.como_str().trim_end_matches(SUFIXO);
    let renomeado = match NomeDeTeste::novo(&format!("{base}-r{SUFIXO}")) {
        Ok(renomeado) => renomeado,
        Err(e) => return passo.falhar(e.to_string()),
    };

    let mut dados = vec![0; tamanho];
    Gerador::do_relogio().encher(&mut dados);
    let dono = match acesso.criar(&nome, &dados) {
        Ok(dono) => dono,
        Err(e) => return passo.falhar(format!("Não criou: {e}")),
    };
    passo.etapa("Criar", true, format!("{tamanho} bytes"));
    passo.etapa(
        "Dono e modo",
        true,
        format!("uid {}, gid {}, modo {:o}", dono.uid, dono.gid, dono.modo),
    );

    // Daqui em diante o arquivo é nosso e precisa sumir, mesmo com erro.
    let mut atual = &nome;
    let esperado = Sha256::digest(&dados);
    let resultado = acesso.ler(&nome).and_then(|lidos| {
        let obtido = Sha256::digest(&lidos);
        passo.etapa("Ler e conferir", obtido == esperado, hex(&obtido));
        if obtido != esperado {
            return Err(io::Error::other("o hash lido difere do gravado"));
        }
        acesso.renomear(&nome, &renomeado)?;
        atual = &renomeado;
        passo.etapa("Renomear", true, renomeado.como_str());
        Ok(())
    });
    let apagado = acesso.apagar(atual);
    passo.etapa(
        "Apagar",
        apagado.is_ok(),
        apagado.map_or_else(|e| e.to_string(), |()| "removido".into()),
    );
    match resultado {
        Ok(()) => passo.concluir("Ciclo completo"),
        Err(e) => passo.falhar(e.to_string()),
    }
}

/// Pasta acessível pelo próprio processo.
pub struct PastaLocal(OwnedFd);

impl PastaLocal {
    pub fn abrir(pasta: &Path) -> io::Result<Self> {
        let flags = OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC;
        Ok(Self(openat(CWD, pasta, flags, Mode::empty())?))
    }

    fn arquivo(&self, nome: &NomeDeTeste, flags: OFlags) -> io::Result<File> {
        let flags = flags | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        Ok(openat(&self.0, nome.como_str(), flags, Mode::from_raw_mode(0o660))?.into())
    }
}

impl AcessoAosSaves for PastaLocal {
    fn criar(&self, nome: &NomeDeTeste, dados: &[u8]) -> io::Result<DonoEModo> {
        let mut arquivo = self.arquivo(nome, OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL)?;
        let gravado = arquivo
            .write_all(dados)
            .and_then(|()| arquivo.sync_all())
            .and_then(|()| Ok(fstat(&arquivo)?));
        match gravado {
            Ok(info) => Ok(DonoEModo {
                uid: info.st_uid,
                gid: info.st_gid,
                modo: info.st_mode & 0o7777,
            }),
            Err(e) => {
                let _ = self.apagar(nome);
                Err(e)
            }
        }
    }

    fn ler(&self, nome: &NomeDeTeste) -> io::Result<Vec<u8>> {
        let mut dados = Vec::new();
        self.arquivo(nome, OFlags::RDONLY)?
            .read_to_end(&mut dados)?;
        Ok(dados)
    }

    fn renomear(&self, de: &NomeDeTeste, para: &NomeDeTeste) -> io::Result<()> {
        // renameat substitui o destino em silêncio; por isso a checagem.
        match statat(&self.0, para.como_str(), AtFlags::SYMLINK_NOFOLLOW) {
            Err(Errno::NOENT) => {}
            Ok(_) => return Err(io::ErrorKind::AlreadyExists.into()),
            Err(e) => return Err(e.into()),
        }
        Ok(renameat(&self.0, de.como_str(), &self.0, para.como_str())?)
    }

    fn apagar(&self, nome: &NomeDeTeste) -> io::Result<()> {
        Ok(unlinkat(&self.0, nome.como_str(), AtFlags::empty())?)
    }
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::gravacao::testes::pasta_temporaria;

    fn rodar(pasta: &Path) -> Passo {
        let nome = NomeDeTeste::novo("heimdall-spike-abc.tmp").unwrap();
        ciclo(
            Passo::novo("teste"),
            &PastaLocal::abrir(pasta).unwrap(),
            nome,
            100_000,
        )
    }

    #[test]
    fn outros_nomes_sao_recusados() {
        for nome in PROIBIDOS {
            assert_eq!(NomeDeTeste::novo(nome), Err(NomeRecusado), "{nome:?}");
        }
        let passo = testar_recusas();
        assert!(passo.ok, "{passo:?}");
        assert!(NomeDeTeste::novo("heimdall-spike-a1-b.tmp").is_ok());
    }

    #[test]
    fn ciclo_nao_deixa_restos_nem_toca_no_vizinho() {
        let pasta = pasta_temporaria("ciclo");
        std::fs::write(pasta.join("save.plr"), b"real").unwrap();
        let passo = rodar(&pasta);
        assert!(passo.ok, "{passo:?}");
        assert_eq!(passo.etapas.len(), 5);
        assert_eq!(std::fs::read(pasta.join("save.plr")).unwrap(), b"real");
        assert_eq!(std::fs::read_dir(&pasta).unwrap().count(), 1);
    }

    #[test]
    fn origem_ou_destino_existente_fica_intacto() {
        for existente in ["heimdall-spike-abc.tmp", "heimdall-spike-abc-r.tmp"] {
            let pasta = pasta_temporaria(existente);
            let alvo = pasta.join(existente);
            std::fs::write(&alvo, b"intacto").unwrap();
            assert!(!rodar(&pasta).ok);
            assert_eq!(std::fs::read(&alvo).unwrap(), b"intacto");
            assert_eq!(std::fs::read_dir(&pasta).unwrap().count(), 1);
        }
    }

    #[test]
    fn link_simbolico_nao_e_seguido() {
        let pasta = pasta_temporaria("link");
        let real = pasta.join("save.wld");
        std::fs::write(&real, b"real").unwrap();
        let link = pasta.join("heimdall-spike-abc.tmp");
        std::os::unix::fs::symlink(&real, link).unwrap();
        let acesso = PastaLocal::abrir(&pasta).unwrap();
        assert!(!rodar(&pasta).ok);
        let nome = NomeDeTeste::novo("heimdall-spike-abc.tmp").unwrap();
        assert!(acesso.ler(&nome).is_err());
        assert_eq!(std::fs::read(&real).unwrap(), b"real");
    }
}
