//! One request over one connection, with a limit of time and of size.

use std::io;
use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::client::conn::http1;
use hyper::header::{AUTHORIZATION, CONNECTION, HOST, HeaderMap, HeaderValue, USER_AGENT};
use hyper::{Method, Request, StatusCode};
use hyper_util::rt::TokioIo;
use tokio::io::{AsyncRead, AsyncWrite};
use tokio::net::TcpStream;
use tokio::time::timeout;
use tokio_rustls::TlsConnector;
use tokio_rustls::rustls::pki_types::ServerName;
use tokio_rustls::rustls::{ClientConfig, RootCertStore, crypto::ring};

use crate::Token;

const HOST_NAME: &str = "www.googleapis.com";
const CONNECT_TIME: Duration = Duration::from_secs(20);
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
        }
    }

    #[cfg(test)]
    pub fn local(port: u16) -> Self {
        Self {
            tls: None,
            host: "127.0.0.1".to_owned(),
            port,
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
        let request = self.request(call, token)?;
        let connect = TcpStream::connect((self.host.as_str(), self.port));
        let stream = match timeout(CONNECT_TIME, connect).await {
            Ok(Ok(stream)) => stream,
            _ => return Err(Fault::Offline),
        };
        let _ = stream.set_nodelay(true);
        let Some(tls) = &self.tls else {
            return exchange(stream, request, call).await;
        };
        let name = ServerName::try_from(self.host.clone()).map_err(|_| Fault::BadRequest)?;
        match timeout(CONNECT_TIME, tls.connect(name, stream)).await {
            Ok(Ok(stream)) => exchange(stream, request, call).await,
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
            .header(CONNECTION, "close")
            .header(AUTHORIZATION, secret);
        for (name, value) in call.headers {
            request = request.header(*name, value);
        }
        request
            .body(Full::new(call.body.clone()))
            .map_err(|_| Fault::BadRequest)
    }
}

async fn exchange<S>(
    stream: S,
    request: Request<Full<Bytes>>,
    call: &Call<'_>,
) -> Result<Reply, Fault>
where
    S: AsyncRead + AsyncWrite + Send + Unpin + 'static,
{
    let (mut sender, connection) = http1::handshake(TokioIo::new(stream))
        .await
        .map_err(|_| Fault::Cut)?;
    // In a set, so that giving up on the request closes the connection.
    let mut background = tokio::task::JoinSet::new();
    background.spawn(async move {
        let _ = connection.await;
    });
    let whole = async {
        let answer = sender.send_request(request).await.map_err(|_| Fault::Cut)?;
        let (head, mut body) = answer.into_parts();
        let success = head.status.is_success();
        let limit = if success { call.limit } else { REFUSAL_LIMIT };
        let mut bytes = Vec::new();
        while let Some(frame) = body.frame().await {
            let frame = match frame {
                Ok(frame) => frame,
                // The status is already an answer.
                Err(_) if !success => break,
                Err(_) => return Err(Fault::Cut),
            };
            let Some(data) = frame.data_ref() else {
                continue;
            };
            if (bytes.len() + data.len()) as u64 > limit {
                if success {
                    return Err(Fault::TooLarge);
                }
                break;
            }
            bytes.extend_from_slice(data);
        }
        Ok(Reply {
            status: head.status,
            headers: head.headers,
            body: bytes,
        })
    };
    timeout(call.time, whole).await.unwrap_or(Err(Fault::Cut))
}
