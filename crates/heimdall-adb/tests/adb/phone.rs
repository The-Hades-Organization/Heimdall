//! A fake `adbd`: one connection per phone, blocking, on a thread of its own.

use std::io::{self, Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::PathBuf;
use std::sync::{Arc, LazyLock};
use std::thread::JoinHandle;
use std::time::Duration;

use heimdall_adb::{Key, KeyStore};
use libadb::keys::rsa::rand_core::OsRng;
use libadb::keys::{AdbKey, KeyName, cert};
use libadb::tls::rustls::client::danger::HandshakeSignatureValid;
use libadb::tls::rustls::crypto::{CryptoProvider, ring, verify_tls13_signature};
use libadb::tls::rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, UnixTime};
use libadb::tls::rustls::server::danger::{ClientCertVerified, ClientCertVerifier};
use libadb::tls::rustls::version::TLS13;
use libadb::tls::rustls::{
    CertificateError, DigitallySignedStruct, DistinguishedName, Error, PeerIncompatible,
    ServerConfig, ServerConnection, SignatureScheme, StreamOwned,
};

const CNXN: u32 = u32::from_le_bytes(*b"CNXN");
const STLS: u32 = u32::from_le_bytes(*b"STLS");
const OPEN: u32 = u32::from_le_bytes(*b"OPEN");
const OKAY: u32 = u32::from_le_bytes(*b"OKAY");
const CLSE: u32 = u32::from_le_bytes(*b"CLSE");
const WRTE: u32 = u32::from_le_bytes(*b"WRTE");
const VERSION: u32 = 0x0100_0001;
const STLS_VERSION: u32 = 0x0100_0000;
const HEADER: usize = 24;
const CHANNEL: u32 = 7;

const STDOUT: u8 = 1;
const STDERR: u8 = 2;
const EXIT: u8 = 3;

/// A client that stops talking fails its test instead of hanging it.
const PATIENCE: Duration = Duration::from_secs(20);

pub type Tls = StreamOwned<ServerConnection, TcpStream>;

/// Making a key takes long without optimizations.
static PHONE_KEY: LazyLock<(Vec<u8>, Vec<u8>)> = LazyLock::new(|| {
    let key = AdbKey::generate(&mut OsRng, KeyName::new("fake@phone").unwrap()).unwrap();
    let certificate = cert::build(&key, &mut OsRng).unwrap();
    (certificate, key.to_pkcs8_der().unwrap().as_bytes().to_vec())
});

static CLIENT_FOLDER: LazyLock<PathBuf> = LazyLock::new(|| {
    let folder = new_folder("client");
    KeyStore::new(folder.clone()).for_pairing().unwrap();
    folder
});

/// The same key for every test that does not care which.
pub fn client_key() -> Key {
    KeyStore::new(CLIENT_FOLDER.clone()).for_pairing().unwrap()
}

/// Empty, and inside the target folder.
pub fn new_folder(name: &str) -> PathBuf {
    let folder = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join(name);
    match std::fs::remove_dir_all(&folder) {
        Ok(()) => {}
        Err(error) => assert_eq!(error.kind(), io::ErrorKind::NotFound),
    }
    folder
}

#[derive(Clone, Copy, Debug)]
pub enum Trust {
    Known,
    Unknown,
}

/// What the phone does once a command is asked for.
pub enum Shell {
    RefuseIt,
    /// The connection falls with the command running.
    Vanish,
    Hang,
    /// Closes the channel with no exit code.
    Forget(&'static [u8]),
    Answer {
        stdout: Vec<Vec<u8>>,
        stderr: &'static [u8],
        code: u8,
    },
}

/// The port, and the thread that returns the command it was asked for.
pub type Serving<T> = (u16, JoinHandle<T>);

pub fn listen<T: Send + 'static>(
    serve: impl FnOnce(TcpStream) -> T + Send + 'static,
) -> Serving<T> {
    // Before the client starts to count the time.
    LazyLock::force(&PHONE_KEY);
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let serving = std::thread::spawn(move || {
        let (socket, _) = listener.accept().unwrap();
        socket.set_read_timeout(Some(PATIENCE)).unwrap();
        socket.set_write_timeout(Some(PATIENCE)).unwrap();
        serve(socket)
    });
    (port, serving)
}

pub fn phone(trust: Trust, shell: Shell) -> Serving<Option<String>> {
    listen(move |socket| serve(socket, trust, shell).ok())
}

fn serve(mut socket: TcpStream, trust: Trust, shell: Shell) -> io::Result<String> {
    receive(&mut socket, CNXN)?;
    send(&mut socket, STLS, [STLS_VERSION, 0], b"")?;
    receive(&mut socket, STLS)?;

    let mut tls = start_tls(socket, trust);
    let banner = b"device::ro.product.name=fake;ro.product.model=fake;\
        ro.product.device=fake;features=shell_v2";
    send(&mut tls, CNXN, [VERSION, 256 * 1024], banner)?;

    let (client, command) = receive(&mut tls, OPEN)?;
    let command = String::from_utf8(command).unwrap();
    let ids = [CHANNEL, client];
    match shell {
        Shell::RefuseIt => send(&mut tls, CLSE, [0, client], b"")?,
        Shell::Vanish => {}
        Shell::Hang => {
            send(&mut tls, OKAY, ids, b"")?;
            // Until the client gives up.
            while tls.read(&mut [0; 64])? > 0 {}
        }
        Shell::Forget(stdout) => {
            send(&mut tls, OKAY, ids, b"")?;
            write(&mut tls, ids, &frame(STDOUT, stdout))?;
            send(&mut tls, CLSE, ids, b"")?;
            while tls.read(&mut [0; 64])? > 0 {}
        }
        Shell::Answer {
            stdout,
            stderr,
            code,
        } => {
            send(&mut tls, OKAY, ids, b"")?;
            write(&mut tls, ids, &frame(STDERR, stderr))?;
            for part in stdout {
                write(&mut tls, ids, &frame(STDOUT, &part))?;
            }
            write(&mut tls, ids, &frame(EXIT, &[code]))?;
        }
    }
    Ok(command)
}

pub fn start_tls(socket: TcpStream, trust: Trust) -> Tls {
    let (certificate, key) = &*PHONE_KEY;
    #[expect(deprecated, reason = "the phone does not need post-quantum algorithms")]
    let provider = Arc::new(ring::default_provider());
    let config = ServerConfig::builder_with_provider(Arc::clone(&provider))
        .with_protocol_versions(&[&TLS13])
        .unwrap()
        .with_client_cert_verifier(Arc::new(Verifier { trust, provider }))
        .with_single_cert(
            vec![CertificateDer::from(certificate.clone())],
            PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(key.clone())),
        )
        .unwrap();
    StreamOwned::new(ServerConnection::new(Arc::new(config)).unwrap(), socket)
}

fn frame(id: u8, payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(payload.len()).unwrap();
    [&[id][..], &length.to_le_bytes(), payload].concat()
}

/// Waits for the client to take it, which it does while it is reading.
fn write(tls: &mut Tls, ids: [u32; 2], payload: &[u8]) -> io::Result<()> {
    send(tls, WRTE, ids, payload)?;
    receive(tls, OKAY).map(drop)
}

fn send(
    stream: &mut impl Write,
    command: u32,
    arguments: [u32; 2],
    payload: &[u8],
) -> io::Result<()> {
    let sum = payload.iter().map(|byte| u32::from(*byte)).sum();
    let length = u32::try_from(payload.len()).unwrap();
    let [first, second] = arguments;
    for word in [command, first, second, length, sum, !command] {
        stream.write_all(&word.to_le_bytes())?;
    }
    stream.write_all(payload)?;
    stream.flush()
}

/// The first argument and the payload of the next `wanted`, skipping the rest.
fn receive(stream: &mut impl Read, wanted: u32) -> io::Result<(u32, Vec<u8>)> {
    loop {
        let mut header = [0; HEADER];
        stream.read_exact(&mut header)?;
        let word = |index: usize| {
            let bytes = header[index * 4..][..4].try_into().unwrap();
            u32::from_le_bytes(bytes)
        };
        let mut payload = vec![0; word(3) as usize];
        stream.read_exact(&mut payload)?;
        if word(0) == wanted {
            return Ok((word(1), payload));
        }
    }
}

/// Asks for a certificate, as `adbd` does, and refuses it the way `adbd` does.
#[derive(Debug)]
struct Verifier {
    trust: Trust,
    provider: Arc<CryptoProvider>,
}

impl ClientCertVerifier for Verifier {
    fn root_hint_subjects(&self) -> &[DistinguishedName] {
        &[]
    }

    fn verify_client_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: UnixTime,
    ) -> Result<ClientCertVerified, Error> {
        match self.trust {
            Trust::Known => Ok(ClientCertVerified::assertion()),
            Trust::Unknown => Err(Error::InvalidCertificate(
                CertificateError::ApplicationVerificationFailure,
            )),
        }
    }

    fn verify_tls12_signature(
        &self,
        _: &[u8],
        _: &CertificateDer<'_>,
        _: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        Err(Error::PeerIncompatible(PeerIncompatible::Tls12NotOffered))
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, Error> {
        let algorithms = &self.provider.signature_verification_algorithms;
        verify_tls13_signature(message, certificate, signed, algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}
