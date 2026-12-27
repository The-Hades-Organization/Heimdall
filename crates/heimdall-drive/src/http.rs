//! Requests, each with a limit of time and of size, over a connection that is kept while
//! they follow each other.

use std::io;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http1;
use hyper::header::{AUTHORIZATION, HOST, HeaderMap, HeaderValue, USER_AGENT};
use hyper::{Method, Request, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::task::JoinSet;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore, crypto::ring};

use crate::Token;

const HOST_NAME: &str = "www.googleapis.com";
const CONNECT_TIME: Duration = Duration::from_secs(20);
/// Short, because a phone changes networks, and a dead connection is only noticed by waiting.
const KEPT_TIME: Duration = Duration::from_secs(10);
/// How much of a refusal is read, to find its reason.
const REFUSAL_LIMIT: u64 = 64 * 1024;

pub struct Call<'a> {
    pub method: Method,
    /// Path and query.
    pub target: &'a str,
    pub headers: &'a [(&'static str, String)],
    pub body: Bytes,
    /// For the body of a success.
    pub limit: u64,
    pub time: Duration,
}

pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

pub enum Fault {
    /// Nothing was sent.
    Offline,
    /// Whoever answered did not prove to be Google.
    Untrusted,
    /// It may have been carried out.
    Cut,
    TooLarge,
    BadRequest,
}

pub struct Http {
    /// `None` only in tests, which talk to a server on this machine.
    tls: Option<TlsConnector>,
    host: String,
    port: u16,
    kept: Mutex<Option<(Link, Instant)>>,
}

struct Link {
    sender: http1::SendRequest<Full<Bytes>>,
    /// In a set, so that dropping the link closes the connection.
    _background: JoinSet<()>,
}

impl Http {
    pub fn google() -> Self {
        let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
        #[expect(
            deprecated,
            reason = "only for lack of post-quantum keys; the other provider needs a C build of its own"
        )]
        let provider = Arc::new(ring::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .expect("ring has the default versions")
            .with_root_certificates(roots)
            .with_no_client_auth();
        Self {
            tls: Some(TlsConnector::from(Arc::new(config))),
            host: HOST_NAME.to_owned(),
            port: 443,
            kept: Mutex::default(),
        }
    }

    #[cfg(test)]
    pub fn local(port: u16) -> Self {
        Self {
            tls: None,
            host: "127.0.0.1".to_owned(),
            port,
            kept: Mutex::default(),
        }
    }

    /// The target of an address that Drive gave, if it is on the same server: the token
    /// goes nowhere else.
    pub fn target_of<'a>(&self, address: &'a str) -> Option<&'a str> {
        let origin = if self.tls.is_some() {
            format!("https://{}", self.host)
        } else {
            format!("http://{}:{}", self.host, self.port)
        };
        address
            .strip_prefix(&origin)
            .filter(|target| target.starts_with('/'))
    }

    pub async fn send(&self, call: &Call<'_>, token: &Token) -> Result<Reply, Fault> {
        let mut request = self.request(call, token)?;
        if let Some(mut link) = self.kept_link().await {
            match timeout(call.time, exchange(&mut link, request, call)).await {
                Ok(Ok((reply, whole))) => {
                    self.keep(link, whole);
                    return Ok(reply);
                }
                // It never left: the server had closed the connection.
                Ok(Err((_, Some(unsent)))) => request = *unsent,
                Ok(Err((fault, None))) => return Err(fault),
                Err(_) => return Err(Fault::Cut),
            }
        }
        let mut link = self.connect().await?;
        match timeout(call.time, exchange(&mut link, request, call)).await {
            Ok(Ok((reply, whole))) => {
                self.keep(link, whole);
                Ok(reply)
            }
            Ok(Err((fault, _))) => Err(fault),
            Err(_) => Err(Fault::Cut),
        }
    }

    async fn kept_link(&self) -> Option<Link> {
        let (mut link, since) = self
            .kept
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()?;
        if since.elapsed() > KEPT_TIME {
            return None;
        }
        let ready = timeout(Duration::from_secs(1), link.sender.ready()).await;
        matches!(ready, Ok(Ok(()))).then_some(link)
    }

    fn keep(&self, link: Link, whole: bool) {
        if whole {
            *self.kept.lock().unwrap_or_else(PoisonError::into_inner) =
                Some((link, Instant::now()));
        }
    }

    async fn connect(&self) -> Result<Link, Fault> {
        let connect = TcpStream::connect((self.host.as_str(), self.port));
        let stream = match timeout(CONNECT_TIME, connect).await {
            Ok(Ok(stream)) => stream,
            _ => return Err(Fault::Offline),
        };
        let _ = stream.set_nodelay(true);
        let Some(tls) = &self.tls else {
            return link(stream).await;
        };
        let name = ServerName::try_from(self.host.clone()).map_err(|_| Fault::BadRequest)?;
        match timeout(CONNECT_TIME, tls.connect(name, stream)).await {
            Ok(Ok(stream)) => link(stream).await,
            Ok(Err(error)) if error.kind() == io::ErrorKind::InvalidData => Err(Fault::Untrusted),
            _ => Err(Fault::Offline),
        }
    }

    fn request(&self, call: &Call<'_>, token: &Token) -> Result<Request<Full<Bytes>>, Fault> {
        let mut secret = HeaderValue::try_from(format!("Bearer {}", token.expose()))
            .map_err(|_| Fault::BadRequest)?;
        secret.set_sensitive(true);
        let mut request = Request::builder()
            .method(call.method.clone())
            .uri(call.target)
            .header(HOST, &self.host)
            .header(USER_AGENT, "Heimdall")
            .header(AUTHORIZATION, secret);
        for (name, value) in call.headers {
            request = request.header(*name, value);
        }
        request
            .body(Full::new(call.body.clone()))
            .map_err(|_| Fault::BadRequest)
    }
}

async fn link<S>(stream: S) -> Result<Link, Fault>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let (sender, connection) = http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|_| Fault::Offline)?;
    let mut background = JoinSet::new();
    background.spawn(async move {
        let _ = connection.await;
    });
    Ok(Link {
        sender,
        _background: background,
    })
}

/// The answer, and whether it was read to its end, so that another can follow it. With the
/// fault comes the request, if none of it was sent.
async fn exchange(
    link: &mut Link,
    request: Request<Full<Bytes>>,
    call: &Call<'_>,
) -> Result<(Reply, bool), (Fault, Option<Box<Request<Full<Bytes>>>>)> {
    let answer = link
        .sender
        .try_send_request(request)
        .await
        .map_err(|mut error| (Fault::Cut, error.take_message().map(Box::new)))?;
    let (head, mut body) = answer.into_parts();
    let success = head.status.is_success();
    let limit = if success { call.limit } else { REFUSAL_LIMIT };
    let mut bytes = Vec::new();
    let mut whole = true;
    while let Some(frame) = body.frame().await {
        let frame = match frame {
            Ok(frame) => frame,
            Err(_) if success => return Err((Fault::Cut, None)),
            // The status is already an answer.
            Err(_) => {
                whole = false;
                break;
            }
        };
        let Some(data) = frame.data_ref() else {
            continue;
        };
        if (bytes.len() + data.len()) as u64 > limit {
            if success {
                return Err((Fault::TooLarge, None));
            }
            whole = false;
            break;
        }
        bytes.extend_from_slice(data);
    }
    let reply = Reply {
        status: head.status,
        headers: head.headers,
        body: bytes,
    };
    Ok((reply, whole))
}
