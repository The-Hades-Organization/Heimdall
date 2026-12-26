//! Transferência de teste por TCP na rede local.
//!
//! O código curto autentica os dois lados por HMAC sobre um desafio, sem
//! trafegar. NÃO há cifra: quem observa a rede vê os dados e pode testar os
//! códigos fora de linha. Basta para dados gerados; o app final precisa de TLS
//! ou Noise.

use std::io::{self, Read, Write};
use std::net::{IpAddr, SocketAddr, TcpListener, TcpStream};
use std::path::Path;
use std::time::{Duration, Instant};

use heimdall_tipos::{Par, Passo};
use hmac::{Hmac, Mac};
use sha2::{Digest, Sha256};

use crate::gravacao::{GravacaoSegura, Hash};
use crate::{Gerador, Progresso, hex};

pub const PORTA: u16 = 47800;
pub const TAMANHO_TESTE: u64 = 10 * 1024 * 1024;
const TAMANHO_MAXIMO: u64 = 64 * 1024 * 1024;
const TENTATIVAS: u32 = 5;
const SAUDACAO: &[u8; 8] = b"HEIMSPK1";
const BLOCO: usize = 64 * 1024;
const ESPERA: Duration = Duration::from_secs(15);

const FIM: u8 = 0;
const ENVIAR: u8 = 1;
const RECEBER: u8 = 2;

pub fn endereco_local(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_private() || v4.is_link_local() || v4.is_loopback(),
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => endereco_local(v4.into()),
            None => v6.is_unique_local() || v6.is_unicast_link_local() || v6.is_loopback(),
        },
    }
}

fn invalido(msg: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, msg.to_owned())
}

fn prova(codigo: &str, desafio: &[u8], papel: &[u8]) -> Hmac<Sha256> {
    let mut mac = Hmac::<Sha256>::new_from_slice(codigo.as_bytes()).expect("aceita qualquer chave");
    mac.update(desafio);
    mac.update(papel);
    mac
}

fn ler<const N: usize>(s: &mut impl Read) -> io::Result<[u8; N]> {
    let mut b = [0; N];
    s.read_exact(&mut b)?;
    Ok(b)
}

fn ler_tamanho(s: &mut impl Read) -> io::Result<u64> {
    match u64::from_be_bytes(ler(s)?) {
        n if n <= TAMANHO_MAXIMO => Ok(n),
        _ => Err(invalido("tamanho acima do limite")),
    }
}

fn preparar(s: &TcpStream) -> io::Result<()> {
    s.set_nodelay(true)?;
    s.set_read_timeout(Some(ESPERA))?;
    s.set_write_timeout(Some(ESPERA))
}

fn enviar_gerado(s: &mut TcpStream, total: u64, avisar: &mut dyn FnMut(u64)) -> io::Result<Hash> {
    let mut gerador = Gerador::do_relogio();
    let mut hash = Sha256::new();
    let mut bloco = vec![0; BLOCO];
    let mut feito = 0;
    while feito < total {
        let n = (total - feito).min(BLOCO as u64) as usize;
        gerador.encher(&mut bloco[..n]);
        hash.update(&bloco[..n]);
        s.write_all(&bloco[..n])?;
        feito += n as u64;
        avisar(feito);
    }
    let hash: Hash = hash.finalize().into();
    s.write_all(&hash)?;
    Ok(hash)
}

/// Recebe para um temporário, que só troca de nome em `concluir`.
fn receber(
    s: &mut TcpStream,
    total: u64,
    destino: &Path,
    avisar: &mut dyn FnMut(u64),
) -> io::Result<(GravacaoSegura, Hash)> {
    let mut gravacao = GravacaoSegura::nova(destino)?;
    let mut bloco = vec![0; BLOCO];
    let mut feito = 0;
    while feito < total {
        let n = (total - feito).min(BLOCO as u64) as usize;
        s.read_exact(&mut bloco[..n])?;
        gravacao.escrever(&bloco[..n])?;
        feito += n as u64;
        avisar(feito);
    }
    Ok((gravacao, ler(s)?))
}

// ---- Par (PC) ----

/// Atende um cliente por vez. Termina após 5 códigos errados.
pub fn servir(
    escuta: &TcpListener,
    pasta: &Path,
    codigo: &str,
    avisar: &mut dyn FnMut(String),
) -> io::Result<()> {
    let mut erros = 0;
    while erros < TENTATIVAS {
        let (mut s, origem) = escuta.accept()?;
        if !endereco_local(origem.ip()) {
            avisar(format!("{origem}: recusado, fora da rede local"));
            continue;
        }
        match autenticar_cliente(&mut s, codigo) {
            Ok(true) => {
                avisar(format!("{origem}: conectado"));
                if let Err(e) = atender(&mut s, pasta, avisar) {
                    avisar(format!("{origem}: {e}"));
                }
            }
            Ok(false) => {
                erros += 1;
                avisar(format!("{origem}: código errado ({erros} de {TENTATIVAS})"));
            }
            Err(e) => avisar(format!("{origem}: {e}")),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::PermissionDenied,
        "muitos códigos errados; reinicie o par para gerar outro",
    ))
}

fn autenticar_cliente(s: &mut TcpStream, codigo: &str) -> io::Result<bool> {
    preparar(s)?;
    let desafio = aleatorio::<16>()?;
    s.write_all(SAUDACAO)?;
    s.write_all(&desafio)?;
    let resposta: [u8; 32] = ler(s)?;
    if prova(codigo, &desafio, b"cliente")
        .verify_slice(&resposta)
        .is_err()
    {
        s.write_all(&[0])?;
        return Ok(false);
    }
    s.write_all(&[1])?;
    s.write_all(&prova(codigo, &desafio, b"par").finalize().into_bytes())?;
    Ok(true)
}

fn atender(s: &mut TcpStream, pasta: &Path, avisar: &mut dyn FnMut(String)) -> io::Result<()> {
    loop {
        match ler::<1>(s)?[0] {
            FIM => return Ok(()),
            ENVIAR => {
                let total = ler_tamanho(s)?;
                // Nome fixo: o cliente não escolhe onde gravar.
                let destino = pasta.join("recebido.bin");
                let (gravacao, esperado) = receber(s, total, &destino, &mut |_| ())?;
                s.write_all(&[1])?;
                let hash = gravacao.concluir(Some(&esperado))?;
                s.write_all(&hash)?;
                avisar(format!("recebeu {total} bytes, SHA-256 {}", hex(&hash)));
            }
            RECEBER => {
                let total = ler_tamanho(s)?;
                let hash = enviar_gerado(s, total, &mut |_| ())?;
                avisar(format!("enviou {total} bytes, SHA-256 {}", hex(&hash)));
            }
            _ => return Err(invalido("pedido desconhecido")),
        }
    }
}

pub fn aleatorio<const N: usize>() -> io::Result<[u8; N]> {
    ler(&mut std::fs::File::open("/dev/urandom")?)
}

// ---- Cliente (celular) ----

pub fn testar(par: &Par, dir: &Path, total: u64, progresso: Progresso) -> Passo {
    let mut passo = Passo::novo("Transferência por Wi-Fi");
    match transferir(par, dir, total, &mut passo, progresso) {
        Ok(()) => passo.concluir(format!(
            "{} MB em cada sentido, hash conferido",
            total / (1024 * 1024)
        )),
        Err(e) => {
            let dica = match e.kind() {
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => {
                    ". Confira a permissão de rede local e o firewall do PC"
                }
                _ => "",
            };
            passo.falhar(format!("{e}{dica}"))
        }
    }
}

pub fn ler_endereco(texto: &str) -> Result<SocketAddr, &'static str> {
    let texto = texto.trim();
    let endereco = texto
        .parse::<SocketAddr>()
        .or_else(|_| texto.parse::<IpAddr>().map(|ip| (ip, PORTA).into()))
        .map_err(|_| "Endereço inválido. Exemplo: 192.168.0.10")?;
    if endereco_local(endereco.ip()) {
        Ok(endereco)
    } else {
        Err("Só endereços da rede local são aceitos")
    }
}

fn transferir(
    par: &Par,
    dir: &Path,
    total: u64,
    passo: &mut Passo,
    progresso: Progresso,
) -> io::Result<()> {
    let endereco = ler_endereco(&par.endereco).map_err(invalido)?;
    let mut s = TcpStream::connect_timeout(&endereco, Duration::from_secs(6))?;
    preparar(&s)?;
    if ler::<8>(&mut s)? != *SAUDACAO {
        return Err(invalido("o endereço não é um par do Heimdall"));
    }
    let desafio: [u8; 16] = ler(&mut s)?;
    let codigo = par.codigo.trim();
    s.write_all(&prova(codigo, &desafio, b"cliente").finalize().into_bytes())?;
    if ler::<1>(&mut s)?[0] != 1 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "código recusado pelo par",
        ));
    }
    prova(codigo, &desafio, b"par")
        .verify_slice(&ler::<32>(&mut s)?)
        .map_err(|_| invalido("o par não provou que conhece o código"))?;
    passo.etapa("Conectar", true, endereco.to_string());

    s.write_all(&[ENVIAR])?;
    s.write_all(&total.to_be_bytes())?;
    let inicio = Instant::now();
    let enviado = enviar_gerado(&mut s, total, &mut |n| progresso("Enviando", n, total))?;
    ler::<1>(&mut s)?; // O par confirma que recebeu tudo.
    let tempo = inicio.elapsed();
    let gravado: Hash = ler(&mut s)?;
    passo.etapa("Enviar", gravado == enviado, velocidade(total, tempo));

    s.write_all(&[RECEBER])?;
    s.write_all(&total.to_be_bytes())?;
    let inicio = Instant::now();
    let destino = dir.join("recebido.bin");
    let (gravacao, esperado) = receber(&mut s, total, &destino, &mut |n| {
        progresso("Recebendo", n, total)
    })?;
    let tempo = inicio.elapsed();
    gravacao.concluir(Some(&esperado))?;
    std::fs::remove_file(&destino)?;
    passo.etapa("Receber", true, velocidade(total, tempo));
    s.write_all(&[FIM])
}

fn velocidade(bytes: u64, tempo: Duration) -> String {
    let s = tempo.as_secs_f64().max(0.001);
    format!("{:.1} MB/s ({s:.2} s)", bytes as f64 / 1e6 / s)
}

#[cfg(test)]
mod testes {
    use super::*;
    use crate::gravacao::testes::pasta_temporaria;

    fn subir(nome: &str) -> (Par, std::path::PathBuf) {
        let pasta = pasta_temporaria(nome);
        let escuta = TcpListener::bind("127.0.0.1:0").unwrap();
        let par = Par {
            endereco: escuta.local_addr().unwrap().to_string(),
            codigo: "123456".into(),
        };
        let do_par = pasta.join("par");
        std::fs::create_dir(&do_par).unwrap();
        std::thread::spawn(move || servir(&escuta, &do_par, "123456", &mut |_| ()));
        (par, pasta)
    }

    #[test]
    fn transfere_nos_dois_sentidos() {
        let (par, pasta) = subir("rede");
        let mut avisos = 0;
        let passo = testar(&par, &pasta, 3_000_001, &mut |_, _, _| avisos += 1);
        assert!(passo.ok, "{passo:?}");
        assert!(avisos > 2);
        let recebido = std::fs::metadata(pasta.join("par/recebido.bin")).unwrap();
        assert_eq!(recebido.len(), 3_000_001);
        assert!(!pasta.join("recebido.bin").exists());
    }

    #[test]
    fn codigo_errado_e_recusado_e_o_par_encerra() {
        let (mut par, pasta) = subir("codigo");
        par.codigo = "000000".into();
        for _ in 0..TENTATIVAS {
            let passo = testar(&par, &pasta, 10, &mut |_, _, _| ());
            assert!(passo.resumo.contains("código recusado"), "{passo:?}");
        }
        par.codigo = "123456".into();
        assert!(!testar(&par, &pasta, 10, &mut |_, _, _| ()).ok);
        assert_eq!(std::fs::read_dir(pasta.join("par")).unwrap().count(), 0);
    }

    #[test]
    fn endereco_publico_e_recusado() {
        assert!(ler_endereco("8.8.8.8").is_err());
        assert!(ler_endereco("exemplo.com").is_err());
        assert_eq!(ler_endereco(" 192.168.0.9 ").unwrap().port(), PORTA);
    }
}
