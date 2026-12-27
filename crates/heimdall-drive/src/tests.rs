use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use heimdall_cloud::{Shelf, ShelfError, Work};
use sha2::{Digest, Sha256};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use crate::http::Http;
use crate::shelf::hex;
use crate::{DriveShelf, Token, Tokens};

const ID: &str = "file-id-0001";

#[derive(Default)]
struct FakeTokens(AtomicUsize);

impl Tokens for FakeTokens {
    fn token(&self) -> Work<'_, Token> {
        let count = self.0.load(Ordering::SeqCst);
        Box::pin(async move { Ok(Token::new(format!("secret-{count}"))) })
    }

    fn renew<'a>(&'a self, _: &'a Token) -> Work<'a, Token> {
        self.0.fetch_add(1, Ordering::SeqCst);
        self.token()
    }
}

#[derive(Clone)]
struct Asked {
    line: String,
    head: String,
    body: Vec<u8>,
}

/// Answers the requests in order, one per connection. An empty answer cuts the connection.
struct Drive {
    port: u16,
    asked: Arc<Mutex<Vec<Asked>>>,
}

impl Drive {
    async fn start(answers: Vec<Vec<u8>>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let asked = Arc::new(Mutex::new(Vec::new()));
        let seen = asked.clone();
        tokio::spawn(async move {
            for answer in answers {
                let (mut stream, _) = listener.accept().await.unwrap();
                let one = read(&mut stream).await;
                seen.lock().unwrap().push(one);
                let answer = match String::from_utf8(answer) {
                    Ok(text) => text.replace("PORT", &port.to_string()).into_bytes(),
                    Err(bytes) => bytes.into_bytes(),
                };
                let _ = stream.write_all(&answer).await;
                let _ = stream.shutdown().await;
            }
        });
        Self { port, asked }
    }

    fn shelf(&self) -> DriveShelf {
        let mut shelf = DriveShelf::with(Http::local(self.port), Arc::new(FakeTokens::default()));
        shelf.tuning.first_wait = Duration::from_millis(2);
        shelf
    }

    fn asked(&self) -> Vec<Asked> {
        self.asked.lock().unwrap().clone()
    }
}

async fn read(stream: &mut TcpStream) -> Asked {
    let mut all = Vec::new();
    let mut buffer = [0; 16 * 1024];
    loop {
        let count = stream.read(&mut buffer).await.unwrap();
        all.extend_from_slice(&buffer[..count]);
        let Some(end) = all.windows(4).position(|four| four == b"\r\n\r\n") else {
            assert_ne!(count, 0, "the request ended in its head");
            continue;
        };
        let head = String::from_utf8(all[..end].to_vec())
            .unwrap()
            .to_lowercase();
        let length = head
            .lines()
            .find_map(|line| line.strip_prefix("content-length: "))
            .map_or(0, |length| length.parse().unwrap());
        if all.len() >= end + 4 + length {
            return Asked {
                line: String::from_utf8_lossy(&all)
                    .lines()
                    .next()
                    .unwrap()
                    .to_owned(),
                head,
                body: all[end + 4..].to_vec(),
            };
        }
        assert_ne!(count, 0, "the request ended in its body");
    }
}

fn answer(status: &str, headers: &str, body: &[u8]) -> Vec<u8> {
    let mut all = format!(
        "HTTP/1.1 {status}\r\nConnection: close\r\nContent-Length: {}\r\n{headers}\r\n",
        body.len()
    )
    .into_bytes();
    all.extend_from_slice(body);
    all
}

fn ok(body: &str) -> Vec<u8> {
    answer("200 OK", "", body.as_bytes())
}

fn refused(status: &str, reason: &str) -> Vec<u8> {
    let body = format!(
        r#"{{"error":{{"code":1,"message":"about a save","errors":[{{"reason":"{reason}"}}]}}}}"#
    );
    answer(status, "", body.as_bytes())
}

fn file(id: &str, content: &[u8]) -> String {
    format!(
        r#"{{"id":"{id}","name":"n","size":"{}","sha256Checksum":"{}","createdTime":"2026-12-27T11:30:00.123Z"}}"#,
        content.len(),
        hex(&Sha256::digest(content))
    )
}

fn opened() -> Vec<u8> {
    answer(
        "200 OK",
        "Location: http://127.0.0.1:PORT/upload/session?upload_id=1\r\n",
        b"",
    )
}

fn is_other<T: std::fmt::Debug>(result: Result<T, ShelfError>, part: &str) {
    match result {
        Err(ShelfError::Other(reason)) => assert!(reason.contains(part), "{reason}"),
        result => panic!("{result:?}"),
    }
}

#[tokio::test]
async fn creates_reads_and_deletes() {
    let drive = Drive::start(vec![
        ok(&format!(r#"{{"ids":["{ID}","file-id-0002"]}}"#)),
        ok(&file(ID, b"content")),
        ok("content"),
        answer("204 No Content", "", b""),
        refused("404 Not Found", "notFound"),
    ])
    .await;
    let shelf = drive.shelf();
    assert_eq!(shelf.reserve(2).await.unwrap(), [ID, "file-id-0002"]);
    let entry = shelf.put(ID, "a \"name\"", b"content").await.unwrap();
    assert_eq!((entry.size, entry.created_ms), (7, 1_798_371_000_123));
    assert_eq!(shelf.get(ID, 7).await.unwrap(), b"content");
    shelf.delete(ID).await.unwrap();
    assert_eq!(shelf.delete(ID).await, Err(ShelfError::NotFound));

    let asked = drive.asked();
    assert_eq!(
        asked[0].line,
        "GET /drive/v3/files/generateIds?space=appDataFolder&count=2 HTTP/1.1"
    );
    assert!(asked[0].head.contains("authorization: bearer secret-0"));
    assert!(
        asked[1]
            .line
            .starts_with("POST /upload/drive/v3/files?uploadType=multipart&fields=id%2Cname")
    );
    let body = String::from_utf8(asked[1].body.clone()).unwrap();
    assert!(body.contains(r#""parents":["appDataFolder"]"#));
    assert!(body.contains(r#""name":"a \"name\"""#));
    assert!(body.contains("\r\n\r\ncontent\r\n--heimdall_"));
    assert_eq!(
        asked[2].line,
        format!("GET /drive/v3/files/{ID}?alt=media HTTP/1.1")
    );
    assert_eq!(
        asked[3].line,
        format!("DELETE /drive/v3/files/{ID} HTTP/1.1")
    );
}

#[tokio::test]
async fn lists_every_page() {
    let page = |id: &str, next: &str| ok(&format!(r#"{{{next}"files":[{}]}}"#, file(id, b"x")));
    let answers = vec![
        page(ID, r#""nextPageToken":"a/b=","#),
        page("file-id-0002", ""),
    ];
    let drive = Drive::start(answers.clone()).await;
    let entries = drive.shelf().list().await.unwrap();
    assert_eq!(entries.len(), 2);
    assert_eq!(entries[1].id, "file-id-0002");
    let asked = drive.asked();
    assert!(asked[0].line.contains("spaces=appDataFolder&"));
    assert!(asked[1].line.contains("&pageToken=a%2Fb%3D "));

    let drive = Drive::start(answers).await;
    let mut shelf = drive.shelf();
    shelf.tuning.max_files = 1;
    is_other(shelf.list().await, "too many files");
}

#[tokio::test]
async fn an_incomplete_list_is_an_error() {
    let drive = Drive::start(vec![
        ok(r#"{"files":[],"incompleteSearch":true}"#),
        ok(r#"{"files":[{"id":"file-id-0001"}]}"#),
        ok("<html>sign in to the wifi</html>"),
        ok("{}"),
    ])
    .await;
    let shelf = drive.shelf();
    assert_eq!(shelf.list().await, Err(ShelfError::Busy));
    for _ in 0..3 {
        is_other(shelf.list().await, "could not be read");
    }
}

#[tokio::test]
async fn an_id_that_exists_counts_only_with_the_same_content() {
    let drive = Drive::start(vec![
        // Created, but the answer was lost.
        Vec::new(),
        refused("409 Conflict", "fileIdInUse"),
        ok(&file(ID, b"content")),
        refused("409 Conflict", "fileIdInUse"),
        ok(&file(ID, b"another")),
    ])
    .await;
    let shelf = drive.shelf();
    assert_eq!(shelf.put(ID, "n", b"content").await.unwrap().id, ID);
    is_other(shelf.put(ID, "n", b"content").await, "not the one");
}

#[tokio::test]
async fn a_wrong_or_missing_checksum_is_not_a_success() {
    let bare = format!(
        r#"{{"id":"{ID}","name":"n","size":"7","createdTime":"2026-12-27T11:30:00.123Z"}}"#
    );
    let drive = Drive::start(vec![
        ok(&file(ID, b"another")),
        ok(&bare),
        ok(&bare),
        ok(&format!(r#"{{"files":[{}]}}"#, file(ID, b"content"))),
        ok("c0ntent"),
    ])
    .await;
    let shelf = drive.shelf();
    is_other(shelf.put(ID, "n", b"content").await, "not the one");
    is_other(shelf.put(ID, "n", b"content").await, "checksum");
    shelf.list().await.unwrap();
    is_other(shelf.get(ID, 100).await, "that arrived");
}

#[tokio::test]
async fn a_large_file_goes_on_from_where_it_was_cut() {
    let content = b"0123456789";
    let drive = Drive::start(vec![
        opened(),
        answer("308 Resume Incomplete", "Range: bytes=0-3\r\n", b""),
        Vec::new(),
        answer("308 Resume Incomplete", "Range: bytes=0-5\r\n", b""),
        ok(&file(ID, content)),
    ])
    .await;
    let mut shelf = drive.shelf();
    shelf.tuning.whole_limit = 5;
    shelf.tuning.piece = 4;
    shelf.put(ID, "n", content).await.unwrap();
    let asked = drive.asked();
    assert!(asked[0].line.contains("uploadType=resumable"));
    assert!(asked[0].head.contains("x-upload-content-length: 10"));
    assert_eq!(asked[1].line, "PUT /upload/session?upload_id=1 HTTP/1.1");
    let ranges = ["bytes 0-3/10", "bytes 4-7/10", "bytes */10", "bytes 6-9/10"];
    for (asked, range) in asked[1..].iter().zip(ranges) {
        assert!(asked.head.contains(&format!("content-range: {range}")));
    }
    assert_eq!(asked[4].body, b"6789");
}

#[tokio::test]
async fn a_large_file_that_cannot_go_on_fails() {
    let content = b"0123456789";
    let elsewhere = answer("200 OK", "Location: https://example.com/upload\r\n", b"");
    let none = || answer("308 Resume Incomplete", "", b"");
    let gone = || refused("404 Not Found", "notFound");
    let drive = Drive::start(vec![
        elsewhere,
        opened(),
        none(),
        none(),
        none(),
        none(),
        opened(),
        gone(),
        opened(),
        gone(),
    ])
    .await;
    let mut shelf = drive.shelf();
    shelf.tuning.whole_limit = 5;
    is_other(shelf.put(ID, "n", content).await, "no address");
    assert_eq!(shelf.put(ID, "n", content).await, Err(ShelfError::Busy));
    assert_eq!(shelf.put(ID, "n", content).await, Err(ShelfError::Busy));
    assert_eq!(drive.asked().len(), 10);
}

#[tokio::test]
async fn a_refused_token_is_renewed_once() {
    let no = || refused("401 Unauthorized", "authError");
    let drive = Drive::start(vec![no(), ok("content"), no(), no()]).await;
    let shelf = drive.shelf();
    assert_eq!(shelf.get(ID, 100).await.unwrap(), b"content");
    assert_eq!(shelf.get(ID, 100).await, Err(ShelfError::NeedsPerson));
    let asked = drive.asked();
    assert!(asked[1].head.contains("bearer secret-1"));
    assert_eq!(asked.len(), 4);
    assert_eq!(format!("{:?}", Token::new("secret".into())), "Token(..)");
}

#[tokio::test]
async fn waits_as_long_as_it_is_told() {
    let busy = |wait: u32| {
        answer(
            "429 Too Many Requests",
            &format!("Retry-After: {wait}\r\n"),
            b"",
        )
    };
    let drive = Drive::start(vec![busy(1), ok("content"), busy(3600)]).await;
    let shelf = drive.shelf();
    let start = Instant::now();
    assert_eq!(shelf.get(ID, 100).await.unwrap(), b"content");
    assert!(start.elapsed() >= Duration::from_secs(1));
    assert_eq!(shelf.get(ID, 100).await, Err(ShelfError::Busy));
}

#[tokio::test]
async fn tells_the_refusals_apart() {
    let no = |reason| refused("403 Forbidden", reason);
    let down = || answer("503 Service Unavailable", "", b"");
    let drive = Drive::start(vec![
        no("storageQuotaExceeded"),
        no("insufficientPermissions"),
        no("accessNotConfigured"),
        no("something new: a save"),
        no("userRateLimitExceeded"),
        down(),
        down(),
        down(),
    ])
    .await;
    let shelf = drive.shelf();
    assert_eq!(shelf.put(ID, "n", b"x").await, Err(ShelfError::Full));
    assert_eq!(shelf.list().await, Err(ShelfError::NeedsPerson));
    is_other(shelf.list().await, "not enabled");
    is_other(shelf.list().await, "403 (no reason)");
    assert_eq!(shelf.list().await, Err(ShelfError::Busy));
    assert_eq!(drive.asked().len(), 8);
}

#[tokio::test]
async fn refuses_a_body_above_the_limit() {
    let endless =
        b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n8\r\n01234567\r\n".to_vec();
    let drive = Drive::start(vec![ok("01234567"), endless]).await;
    let shelf = drive.shelf();
    for _ in 0..2 {
        is_other(shelf.get(ID, 7).await, "larger than the limit");
    }
}

#[tokio::test]
async fn a_body_cut_short_is_not_a_success() {
    let short = b"HTTP/1.1 200 OK\r\nContent-Length: 8\r\n\r\n0123".to_vec();
    let drive = Drive::start(vec![short; 4]).await;
    assert_eq!(drive.shelf().get(ID, 100).await, Err(ShelfError::Offline));
}

#[tokio::test]
async fn keeps_the_connection_and_replaces_a_closed_one() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let shelf = DriveShelf::with(Http::local(port), Arc::new(FakeTokens::default()));
    let server = tokio::spawn(async move {
        for _ in 0..2 {
            let (mut stream, _) = listener.accept().await.unwrap();
            for body in ["one", "two"] {
                read(&mut stream).await;
                let answer = format!("HTTP/1.1 200 OK\r\nContent-Length: 3\r\n\r\n{body}");
                stream.write_all(answer.as_bytes()).await.unwrap();
            }
        }
    });
    let start = Instant::now();
    for body in ["one", "two", "one", "two"] {
        assert_eq!(shelf.get(ID, 3).await.unwrap(), body.as_bytes());
        // For the close to arrive.
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    server.await.unwrap();
    // Without the wait of a failure.
    assert!(start.elapsed() < Duration::from_secs(1));
}

#[tokio::test]
async fn no_network_is_offline() {
    let port = TcpListener::bind("127.0.0.1:0")
        .await
        .unwrap()
        .local_addr()
        .unwrap()
        .port();
    let shelf = DriveShelf::with(Http::local(port), Arc::new(FakeTokens::default()));
    assert_eq!(shelf.list().await, Err(ShelfError::Offline));
}

#[tokio::test]
async fn never_asks_for_a_folder() {
    let drive = Drive::start(Vec::new()).await;
    let shelf = drive.shelf();
    for id in ["", "root", "appDataFolder", "../../about", "file-id?x=1"] {
        is_other(shelf.delete(id).await, "not the id");
    }
}

/// The only one that leaves this machine: with a token that is not one, Google has to
/// answer 401, which proves the certificate, the address and the reading of the refusal.
#[tokio::test]
#[ignore = "needs the network"]
async fn google_refuses_a_made_up_token() {
    let shelf = DriveShelf::new(Arc::new(FakeTokens::default()));
    assert_eq!(shelf.list().await, Err(ShelfError::NeedsPerson));
}
