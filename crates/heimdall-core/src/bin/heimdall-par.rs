//! Faz o PC de segundo aparelho no teste de rede.
//!
//! Uso: heimdall-par [--pasta PASTA] [--porta PORTA]

use std::net::{IpAddr, TcpListener, UdpSocket};
use std::path::PathBuf;
use std::process::ExitCode;

use heimdall_core::rede;

fn main() -> ExitCode {
    match executar() {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            eprintln!("Erro: {e}");
            ExitCode::FAILURE
        }
    }
}

fn executar() -> Result<(), Box<dyn std::error::Error>> {
    let mut pasta = PathBuf::from("saida/par");
    let mut porta = rede::PORTA;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let valor = args.next().ok_or("Uso: [--pasta PASTA] [--porta PORTA]")?;
        match arg.as_str() {
            "--pasta" => pasta = valor.into(),
            "--porta" => porta = valor.parse()?,
            _ => return Err(format!("Opção desconhecida: {arg}").into()),
        }
    }
    std::fs::create_dir_all(&pasta)?;
    let codigo = format!("{:06}", u64::from_be_bytes(rede::aleatorio()?) % 1_000_000);
    let ip = ip_local()?;
    if !rede::endereco_local(ip) {
        return Err(format!("{ip} não é da rede local").into());
    }
    // Só a interface da rede local: VPN e pontes ficam de fora.
    let escuta = TcpListener::bind((ip, porta))?;
    println!("Endereço: {}", escuta.local_addr()?);
    println!("Código:   {codigo}");
    println!("Pasta:    {}", pasta.canonicalize()?.display());
    println!("Ctrl+C encerra.");
    rede::servir(&escuta, &pasta, &codigo, &mut |linha| println!("{linha}"))?;
    Ok(())
}

/// Endereço da rota padrão. `connect` em UDP não envia nada.
fn ip_local() -> std::io::Result<IpAddr> {
    let s = UdpSocket::bind("0.0.0.0:0")?;
    s.connect("192.0.2.1:9")?;
    Ok(s.local_addr()?.ip())
}
