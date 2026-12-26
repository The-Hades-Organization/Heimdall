//! Heimdall as an ADB client of the phone it runs on. No Tauri and no Android.
//!
//! Every connection goes to `127.0.0.1`, over TLS, and serves one request.

mod command;
mod error;
mod key;

use std::fmt::Display;
use std::net::Ipv4Addr;
use std::time::Duration;

use libadb::error::AuthError;
use libadb::keys::rsa::rand_core::OsRng;
use libadb::pairing::PairingError;
use libadb::shell::v2::{self, Frame};
use libadb::transport::tls::MaybeTls;
use libadb::{Connection, ConnectionConfig, Error, Feature, HostBanner, TokioTcp};
use tokio::net::TcpStream;
use tokio::time::timeout;

pub use command::{Command, InvalidCommand, MAX_ARGUMENT_BYTES};
pub use error::{Doubt, Obstacle, PairError, RunError};
pub use key::{Key, KeyError, KeyStore};

/// The phone answers itself, so silence means nobody is listening.
const CONNECT_LIMIT: Duration = Duration::from_secs(5);
const PAIR_LIMIT: Duration = Duration::from_secs(15);
const GRANT_LIMITS: Limits = Limits {
    time: Duration::from_secs(10),
    stdout: 16 * 1024,
};

const PAIRING_CODE_DIGITS: usize = 6;

/// Largest packet accepted from the phone, and the buffer it is read into.
const PACKET_BYTES: u32 = 64 * 1024;
/// Only read by whoever looks at the log, so the rest is dropped.
const MAX_STDERR_BYTES: usize = 16 * 1024;

/// Exit codes of a shell that could not start the program.
const NOT_EXECUTABLE: u8 = 126;
const NOT_FOUND: u8 = 127;

type Socket = MaybeTls<TokioTcp>;

/// What a program may take before giving up on it.
#[derive(Clone, Copy, Debug)]
pub struct Limits {
    /// Counted from the moment the program is asked for.
    pub time: Duration,
    pub stdout: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Output {
    pub stdout: Vec<u8>,
    /// For the log. Cut at the end when too long.
    pub stderr: String,
}

/// Puts `key` among the ones the phone trusts. `port` is the one of the pairing
/// window, which is not the one of the connections.
pub async fn pair(port: u16, key: &Key, code: &str) -> Result<(), PairError> {
    if code.len() != PAIRING_CODE_DIGITS || !code.bytes().all(|b| b.is_ascii_digit()) {
        return Err(PairError::WrongCode);
    }
    let pairing = async {
        let mut socket = dial(port).await.map_err(PairError::Unreachable)?;
        libadb::pairing::pair(&mut socket, &key.tls, &key.adb, code, &mut OsRng)
            .await
            .map_err(|error| match error {
                PairingError::WrongCode => PairError::WrongCode,
                other => PairError::Unreachable(other.to_string()),
            })
    };
    match timeout(PAIR_LIMIT, pairing).await {
        Ok(paired) => paired.map(drop),
        Err(_) => Err(PairError::Unreachable("no answer while pairing".into())),
    }
}

/// Whether the phone takes `key` at this port.
pub async fn check(port: u16, key: &Key) -> Result<(), Obstacle> {
    connect(port, key).await.map(drop)
}

/// Runs `command` with the shell uid and returns what it wrote, if it ended well.
pub async fn run(
    port: u16,
    key: &Key,
    command: &Command,
    limits: Limits,
) -> Result<Output, RunError> {
    let mut connection = connect(port, key).await.map_err(RunError::NotStarted)?;
    connection
        .require_feature(Feature::ShellV2)
        .map_err(|error| RunError::NotStarted(Obstacle::Unreachable(error.to_string())))?;

    let running = collect(&mut connection, command, limits.stdout);
    let (output, code) = match timeout(limits.time, running).await {
        Ok(ended) => ended.map_err(RunError::Unsure)?,
        Err(_) => return Err(RunError::Unsure(Doubt::TimedOut)),
    };
    match code {
        0 => Ok(output),
        NOT_EXECUTABLE | NOT_FOUND if output.stdout.is_empty() => {
            Err(RunError::NotStarted(Obstacle::CannotRun(output.stderr)))
        }
        code => Err(RunError::Unsure(Doubt::Unclear(format!(
            "exit code {code}: {}",
            output.stderr
        )))),
    }
}

/// Lets `package` turn Wireless debugging on by itself from now on.
pub async fn grant_secure_settings(port: u16, key: &Key, package: &str) -> Result<(), RunError> {
    let command = Command::grant_secure_settings(package)
        .map_err(|error| RunError::NotStarted(Obstacle::CannotRun(error.to_string())))?;
    run(port, key, &command, GRANT_LIMITS).await.map(drop)
}

async fn dial(port: u16) -> Result<Socket, String> {
    let connect = async {
        let stream = TcpStream::connect((Ipv4Addr::LOCALHOST, port)).await?;
        stream.set_nodelay(true)?;
        Ok::<_, std::io::Error>(stream)
    };
    match timeout(CONNECT_LIMIT, connect).await {
        Ok(Ok(stream)) => Ok(MaybeTls::plain(TokioTcp::new(stream))),
        Ok(Err(error)) => Err(error.to_string()),
        Err(_) => Err("no answer to the connection".into()),
    }
}

async fn connect(port: u16, key: &Key) -> Result<Connection<Socket>, Obstacle> {
    let socket = dial(port).await.map_err(Obstacle::Unreachable)?;
    let handshake = Connection::connect_tls_only(
        socket,
        HostBanner::Features(&[Feature::ShellV2]),
        ConnectionConfig::new().with_max_payload(PACKET_BYTES),
        &key.tls,
    );
    match timeout(CONNECT_LIMIT, handshake).await {
        Ok(Ok(connection)) => Ok(connection),
        Ok(Err(Error::Auth(AuthError::TlsKeyNotTrusted))) => Err(Obstacle::KeyRefused),
        Ok(Err(error)) => Err(Obstacle::Unreachable(error.to_string())),
        Err(_) => Err(Obstacle::Unreachable("no answer to the handshake".into())),
    }
}

/// From the first line on, the command may already be running.
async fn collect(
    connection: &mut Connection<Socket>,
    command: &Command,
    max_stdout: usize,
) -> Result<(Output, u8), Doubt> {
    let mut buffer = vec![0; PACKET_BYTES as usize];
    let mut shell = v2::open(connection, command.as_str(), &mut buffer)
        .await
        .map_err(unclear)?;
    shell.close_stdin().await.map_err(unclear)?;

    let mut stdout = Vec::new();
    let mut stderr = Vec::new();
    loop {
        match shell.read_frame().await.map_err(unclear)? {
            Frame::Stdout(bytes) if stdout.len() + bytes.len() > max_stdout => {
                return Err(Doubt::TooLarge);
            }
            Frame::Stdout(bytes) => stdout.extend_from_slice(&bytes),
            Frame::Stderr(bytes) => {
                let room = MAX_STDERR_BYTES - stderr.len();
                stderr.extend_from_slice(&bytes[..bytes.len().min(room)]);
            }
            Frame::Exit(code) => {
                let stderr = String::from_utf8_lossy(&stderr).into_owned();
                return Ok((Output { stdout, stderr }, code));
            }
            Frame::Other { id, .. } => {
                return Err(Doubt::Unclear(format!("frame {id} is not of a phone")));
            }
        }
    }
}

fn unclear(error: impl Display) -> Doubt {
    Doubt::Unclear(error.to_string())
}
