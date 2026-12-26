//! The encrypted connection: the Noise protocol over TCP.
//!
//! Pairing uses the XKpsk3 pattern: whoever scans knows the key of the phone
//! that shows the code, and proves with the secret that it saw the code. After
//! that, KK: each side only talks to the exact key it saved.

use std::io;
use std::net::SocketAddr;
use std::time::Duration;

use serde::Serialize;
use serde::de::DeserializeOwned;
use snow::{Builder, HandshakeState, TransportState};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpStream;
use tokio::time::timeout;

use crate::store::{Identity, Key};
use crate::{Result, messages};

const SESSION: &str = "Noise_KK_25519_ChaChaPoly_BLAKE2s";
const PAIRING: &str = "Noise_XKpsk3_25519_ChaChaPoly_BLAKE2s";
const SECRET_POSITION: u8 = 3;

/// Start of every connection, followed by its [`Purpose`]. The handshake covers
/// it, so nobody can change it on the way.
const GREETING: &[u8; 4] = b"HDL1";

/// Limit of the Noise protocol for one message, encrypted.
const MAX_FRAME: usize = 65535;
const TAG: usize = 16;
/// Content of one frame, next to the byte that says what it is.
pub const MAX_CHUNK: usize = MAX_FRAME - TAG - 1;

/// No handshake message carries content, so they are all small.
const MAX_HANDSHAKE: usize = 256;

/// Enough for the catalog of thousands of saves.
const MAX_MESSAGE: usize = 4 * 1024 * 1024;

const PART: u8 = 0;
const END: u8 = 1;
const DATA: u8 = 2;
const ABORT: u8 = 3;

/// Why a connection cannot go on.
#[derive(Debug)]
pub enum Fault {
    /// Fell, or took too long.
    Lost,
    /// The other side does not follow the protocol.
    Garbled(&'static str),
}

pub type Wire<T> = std::result::Result<T, Fault>;

impl Fault {
    pub fn message(&self) -> &'static str {
        match self {
            Self::Lost => messages::DISCONNECTED,
            Self::Garbled(what) => {
                eprintln!("the other phone broke the protocol: {what}");
                messages::GARBLED
            }
        }
    }
}

impl From<io::Error> for Fault {
    fn from(_: io::Error) -> Self {
        Self::Lost
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Purpose {
    Session,
    Pairing,
}

impl Purpose {
    fn greeting(self) -> [u8; 5] {
        let [a, b, c, d] = *GREETING;
        let purpose = match self {
            Self::Session => b'S',
            Self::Pairing => b'P',
        };
        [a, b, c, d, purpose]
    }
}

pub struct Connection {
    stream: TcpStream,
    noise: TransportState,
    limit: Duration,
    /// As it came from the network, and then decrypted.
    received: Vec<u8>,
    plain: Vec<u8>,
}

/// A piece of a parcel.
pub enum Chunk {
    Data(Vec<u8>),
    /// The sender could not read the rest.
    Aborted,
}

pub fn new_identity() -> Result<Identity> {
    let make = || {
        let pair = Builder::new(SESSION.parse().ok()?)
            .generate_keypair()
            .ok()?;
        Some(Identity {
            private: pair.private.try_into().ok()?,
            public: pair.public.try_into().ok()?,
        })
    };
    make().ok_or_else(|| messages::NO_RANDOM.into())
}

pub fn random<const N: usize>() -> Result<[u8; N]> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|error| {
        eprintln!("random: {error}");
        messages::NO_RANDOM
    })?;
    Ok(bytes)
}

/// Starts a handshake with `remote`. With a secret, to be paired with it.
///
/// `limit` is the deadline for the whole handshake, and then for each frame.
pub async fn connect(
    mut stream: TcpStream,
    identity: &Identity,
    remote: &Key,
    secret: Option<&Key>,
    limit: Duration,
) -> Wire<Connection> {
    let purpose = match secret {
        Some(_) => Purpose::Pairing,
        None => Purpose::Session,
    };
    let greeting = purpose.greeting();
    let noise = builder(&greeting, purpose, &identity.private, secret)
        .and_then(|builder| builder.remote_public_key(remote)?.build_initiator())
        .map_err(|_| Fault::Garbled("handshake setup"))?;
    in_time(limit, async {
        stream.write_all(&greeting).await?;
        shake_hands(stream, noise, limit).await
    })
    .await
}

/// Reads what an incoming connection is for.
pub async fn greet(stream: &mut TcpStream, limit: Duration) -> Wire<Purpose> {
    let mut greeting = [0; 5];
    in_time(limit, async {
        stream.read_exact(&mut greeting).await?;
        Ok(())
    })
    .await?;
    [Purpose::Session, Purpose::Pairing]
        .into_iter()
        .find(|purpose| purpose.greeting() == greeting)
        .ok_or(Fault::Garbled("greeting"))
}

/// Answers the paired phone.
pub async fn answer(
    stream: TcpStream,
    identity: &Identity,
    peer: &Key,
    limit: Duration,
) -> Wire<Connection> {
    let purpose = Purpose::Session;
    let greeting = purpose.greeting();
    let noise = builder(&greeting, purpose, &identity.private, None)
        .and_then(|builder| builder.remote_public_key(peer)?.build_responder())
        .map_err(|_| Fault::Garbled("handshake setup"))?;
    in_time(limit, shake_hands(stream, noise, limit)).await
}

/// Answers a phone that says it scanned the code.
pub async fn answer_pairing(
    stream: TcpStream,
    identity: &Identity,
    secret: &Key,
    limit: Duration,
) -> Wire<Connection> {
    let purpose = Purpose::Pairing;
    let greeting = purpose.greeting();
    let noise = builder(&greeting, purpose, &identity.private, Some(secret))
        .and_then(Builder::build_responder)
        .map_err(|_| Fault::Garbled("handshake setup"))?;
    in_time(limit, shake_hands(stream, noise, limit)).await
}

fn builder<'a>(
    greeting: &'a [u8],
    purpose: Purpose,
    private: &'a Key,
    secret: Option<&'a Key>,
) -> std::result::Result<Builder<'a>, snow::Error> {
    let pattern = match purpose {
        Purpose::Session => SESSION,
        Purpose::Pairing => PAIRING,
    };
    let builder = Builder::new(pattern.parse()?)
        .prologue(greeting)?
        .local_private_key(private)?;
    match secret {
        Some(secret) => builder.psk(SECRET_POSITION, secret),
        None => Ok(builder),
    }
}

async fn shake_hands(
    mut stream: TcpStream,
    mut noise: HandshakeState,
    limit: Duration,
) -> Wire<Connection> {
    // Requests and answers are small and alternate.
    stream.set_nodelay(true)?;
    let mut buffer = [0; MAX_HANDSHAKE];
    while !noise.is_handshake_finished() {
        if noise.is_my_turn() {
            let length = noise
                .write_message(&[], &mut buffer)
                .map_err(|_| Fault::Garbled("handshake"))?;
            stream.write_all(&(length as u16).to_be_bytes()).await?;
            stream.write_all(&buffer[..length]).await?;
        } else {
            let length = usize::from(stream.read_u16().await?);
            let message = buffer
                .get_mut(..length)
                .ok_or(Fault::Garbled("handshake size"))?;
            stream.read_exact(message).await?;
            noise
                .read_message(message, &mut [0; MAX_HANDSHAKE])
                .map_err(|_| Fault::Garbled("not who was expected"))?;
        }
    }
    let noise = noise
        .into_transport_mode()
        .map_err(|_| Fault::Garbled("handshake"))?;
    Ok(Connection {
        stream,
        noise,
        limit,
        received: vec![0; MAX_FRAME],
        plain: vec![0; MAX_FRAME],
    })
}

async fn in_time<T>(limit: Duration, future: impl Future<Output = Wire<T>>) -> Wire<T> {
    timeout(limit, future).await.unwrap_or(Err(Fault::Lost))
}

/// Dropping any of these halfway leaves the connection useless, so whoever
/// gives up on one must close it.
impl Connection {
    /// The key that the other side proved to have.
    pub fn remote_key(&self) -> Option<Key> {
        self.noise.get_remote_static()?.try_into().ok()
    }

    pub fn remote_address(&self) -> Wire<SocketAddr> {
        Ok(self.stream.peer_addr()?)
    }

    pub async fn send(&mut self, message: &impl Serialize) -> Wire<()> {
        let data = serde_json::to_vec(message).map_err(|_| Fault::Garbled("own message"))?;
        if data.len() > MAX_MESSAGE {
            return Err(Fault::Garbled("own message size"));
        }
        let mut chunks = data.chunks(MAX_CHUNK).peekable();
        while let Some(chunk) = chunks.next() {
            let kind = if chunks.peek().is_some() { PART } else { END };
            self.write(kind, chunk).await?;
        }
        Ok(())
    }

    pub async fn receive<T: DeserializeOwned>(&mut self) -> Wire<T> {
        self.receive_within(self.limit).await
    }

    /// `patience` covers what the other phone does before it starts to answer.
    pub async fn receive_within<T: DeserializeOwned>(&mut self, patience: Duration) -> Wire<T> {
        let mut message = Vec::new();
        let mut limit = patience;
        loop {
            let (kind, chunk) = self.read(limit).await?;
            if message.len() + chunk.len() > MAX_MESSAGE {
                return Err(Fault::Garbled("message size"));
            }
            message.extend_from_slice(chunk);
            match kind {
                // Empty ones could go on forever.
                PART if !chunk.is_empty() => {}
                END => break,
                _ => return Err(Fault::Garbled("frame out of place")),
            }
            limit = self.limit;
        }
        serde_json::from_slice(&message).map_err(|_| Fault::Garbled("message"))
    }

    /// `chunk` is neither empty nor larger than [`MAX_CHUNK`].
    pub async fn send_data(&mut self, chunk: &[u8]) -> Wire<()> {
        self.write(DATA, chunk).await
    }

    /// The start of a message that may never end.
    #[cfg(test)]
    pub async fn send_part(&mut self, chunk: &[u8]) -> Wire<()> {
        self.write(PART, chunk).await
    }

    pub async fn abort_data(&mut self) -> Wire<()> {
        self.write(ABORT, &[]).await
    }

    /// The data is never empty.
    pub async fn receive_data(&mut self) -> Wire<Chunk> {
        match self.read(self.limit).await? {
            (DATA, chunk) if !chunk.is_empty() => Ok(Chunk::Data(chunk.to_vec())),
            (ABORT, _) => Ok(Chunk::Aborted),
            _ => Err(Fault::Garbled("frame out of place")),
        }
    }

    async fn write(&mut self, kind: u8, content: &[u8]) -> Wire<()> {
        let mut plain = Vec::with_capacity(content.len() + 1);
        plain.push(kind);
        plain.extend_from_slice(content);
        let mut frame = vec![0; plain.len() + TAG + 2];
        let length = self
            .noise
            .write_message(&plain, &mut frame[2..])
            .map_err(|_| Fault::Garbled("encryption"))?;
        frame[..2].copy_from_slice(&(length as u16).to_be_bytes());
        let stream = &mut self.stream;
        in_time(self.limit, async { Ok(stream.write_all(&frame).await?) }).await
    }

    async fn read(&mut self, limit: Duration) -> Wire<(u8, &[u8])> {
        let (stream, received) = (&mut self.stream, &mut self.received);
        let length = in_time(limit, async {
            let length = usize::from(stream.read_u16().await?);
            stream.read_exact(&mut received[..length]).await?;
            Ok(length)
        })
        .await?;
        let length = self
            .noise
            .read_message(&self.received[..length], &mut self.plain)
            .map_err(|_| Fault::Garbled("encryption"))?;
        match self.plain[..length].split_first() {
            Some((kind, content)) => Ok((*kind, content)),
            None => Err(Fault::Garbled("empty frame")),
        }
    }
}
