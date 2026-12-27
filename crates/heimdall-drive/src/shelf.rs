//! The files, over the REST API of Drive, version 3.
//!
//! Sources, read on 2026-12-27, under `developers.google.com/workspace/drive/api`:
//! `guides/manage-uploads`, `guides/handle-errors`, `guides/appdata`,
//! `reference/rest/v3/files/list` and `reference/rest/v3/files/generateIds`.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};

use bytes::Bytes;
use heimdall_cloud::{Entry, Shelf, ShelfError, Work};
use hyper::header::{LOCATION, RANGE, RETRY_AFTER};
use hyper::{Method, StatusCode};
use sha2::{Digest, Sha256};
use tokio::time::sleep;

use crate::Tokens;
use crate::http::{Call, Fault, Http, Reply};
use crate::reply::{FILE_FIELDS, File, Ids, Page, parse, passing, refusal};

const FOLDER: &str = "appDataFolder";
const FILES: &str = "/drive/v3/files";
const UPLOAD: &str = "/upload/drive/v3/files";

const PAGE_FILES: usize = 1000;
const MAX_FILES: usize = 20_000;
const MAX_PAGES: usize = 200;
const MAX_IDS: usize = 1000;
const JSON_LIMIT: u64 = 8 * 1024 * 1024;

const SHORT: Duration = Duration::from_secs(60);
/// For a body of some megabytes on a bad connection.
const LONG: Duration = Duration::from_secs(180);
const DOWNLOAD: Duration = Duration::from_secs(15 * 60);

const TRIES: u32 = 4;
/// With a longer wait asked by Drive, the answer is `Busy`, and the caller decides when.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

pub struct DriveShelf {
    http: Http,
    tokens: Arc<dyn Tokens>,
    /// Checksums that Drive gave, by id: a file never changes, so they stay true.
    known: Mutex<HashMap<String, String>>,
    pub(crate) tuning: Tuning,
}

/// Changed only by the tests, which have no time nor megabytes to spend.
pub(crate) struct Tuning {
    pub first_wait: Duration,
    /// Above it, the upload is one that can be resumed.
    pub whole_limit: usize,
    /// A multiple of 256 KiB, which Drive demands.
    pub piece: usize,
    pub max_files: usize,
}

impl DriveShelf {
    pub fn new(tokens: Arc<dyn Tokens>) -> Self {
        Self::with(Http::google(), tokens)
    }

    pub(crate) fn with(http: Http, tokens: Arc<dyn Tokens>) -> Self {
        Self {
            http,
            tokens,
            known: Mutex::default(),
            tuning: Tuning {
                first_wait: Duration::from_secs(1),
                whole_limit: 5_000_000,
                piece: 2 * 1024 * 1024,
                max_files: MAX_FILES,
            },
        }
    }

    /// Asks until there is an answer that waiting does not change. Everything asked here
    /// can be repeated: a file is created with an id of its own.
    async fn ask(&self, call: &Call<'_>) -> Result<Reply, ShelfError> {
        let mut attempt = 0;
        loop {
            attempt += 1;
            let (error, wait) = match self.ask_once(call).await? {
                Ok(reply) => return Ok(reply),
                Err(passing) => passing,
            };
            let wait = wait.unwrap_or_else(|| self.wait(attempt));
            if attempt == TRIES || wait > LONGEST_WAIT {
                return Err(error);
            }
            sleep(wait).await;
        }
    }

    /// The inner error is one that may pass, with the wait that Drive asked for.
    async fn ask_once(
        &self,
        call: &Call<'_>,
    ) -> Result<Result<Reply, (ShelfError, Option<Duration>)>, ShelfError> {
        let mut token = self.tokens.token().await?;
        let mut renewed = false;
        loop {
            let reply = match self.http.send(call, &token).await {
                Ok(reply) => reply,
                Err(Fault::Cut) => return Ok(Err((ShelfError::Offline, None))),
                Err(Fault::Offline) => return Err(ShelfError::Offline),
                Err(Fault::Untrusted) => {
                    return Err(other("the certificate of the server was refused"));
                }
                Err(Fault::TooLarge) => return Err(other("the file is larger than the limit")),
                Err(Fault::BadRequest) => return Err(other("the request could not be made")),
            };
            if reply.status == StatusCode::UNAUTHORIZED {
                if renewed {
                    return Err(ShelfError::NeedsPerson);
                }
                renewed = true;
                token = self.tokens.renew(&token).await?;
                continue;
            }
            if passing(&reply) {
                return Ok(Err((ShelfError::Busy, retry_after(&reply))));
            }
            return Ok(Ok(reply));
        }
    }

    /// Doubles each time, plus up to a half, so that two phones do not go on together.
    fn wait(&self, attempt: u32) -> Duration {
        let wait = self.tuning.first_wait * 2_u32.pow(attempt - 1);
        let nanos = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .map_or(0, |now| now.subsec_nanos());
        wait + wait * (nanos / 1000 % 500) / 1000
    }

    async fn fetch(&self, target: &str) -> Result<Reply, ShelfError> {
        let reply = self
            .ask(&Call {
                method: Method::GET,
                target,
                headers: &[],
                body: Bytes::new(),
                limit: JSON_LIMIT,
                time: SHORT,
            })
            .await?;
        expect(reply, StatusCode::OK)
    }

    async fn list_all(&self) -> Result<Vec<Entry>, ShelfError> {
        let mut entries = Vec::new();
        let mut seen = HashSet::new();
        let mut next = String::new();
        for _ in 0..MAX_PAGES {
            let target = format!(
                "{FILES}?spaces={FOLDER}&pageSize={PAGE_FILES}&fields={}{next}",
                encode(&format!(
                    "nextPageToken,incompleteSearch,files({FILE_FIELDS})"
                )),
            );
            let page: Page = parse(&self.fetch(&target).await?)?;
            if page.incomplete_search {
                return Err(ShelfError::Busy);
            }
            for file in page.files {
                // A file created meanwhile can push another to the next page as well.
                if seen.insert(file.id.clone()) {
                    entries.push(file.entry()?);
                }
            }
            if entries.len() > self.tuning.max_files {
                return Err(other("there are too many files on Drive"));
            }
            match page.next_page_token {
                Some(token) if !token.is_empty() => {
                    next = format!("&pageToken={}", encode(&token));
                }
                _ => {
                    let known = entries
                        .iter()
                        .filter_map(|entry| Some((entry.id.clone(), entry.sha256.clone()?)));
                    *self.known.lock().unwrap_or_else(PoisonError::into_inner) = known.collect();
                    return Ok(entries);
                }
            }
        }
        Err(other("the list of files on Drive does not end"))
    }

    async fn reserve_ids(&self, count: usize) -> Result<Vec<String>, ShelfError> {
        let mut ids = Vec::new();
        while ids.len() < count {
            let more = (count - ids.len()).min(MAX_IDS);
            let target = format!("{FILES}/generateIds?space={FOLDER}&count={more}");
            let answer: Ids = parse(&self.fetch(&target).await?)?;
            if answer.ids.len() != more {
                return Err(other("Drive gave another number of ids"));
            }
            for id in &answer.ids {
                check_id(id)?;
            }
            ids.extend(answer.ids);
        }
        Ok(ids)
    }

    async fn create(&self, id: &str, name: &str, content: &[u8]) -> Result<Entry, ShelfError> {
        check_id(id)?;
        let hash = hex(&Sha256::digest(content));
        let about = serde_json::json!({
            "id": id,
            "name": name,
            "parents": [FOLDER],
            "mimeType": "application/octet-stream",
        })
        .to_string();
        let reply = if content.len() <= self.tuning.whole_limit {
            self.send_whole(&about, &hash, content).await?
        } else {
            self.send_in_pieces(&about, content).await?
        };
        let mut entry = match reply.status {
            StatusCode::OK | StatusCode::CREATED => parse::<File>(&reply)?.entry()?,
            // Gone or not visible yet: the next try tells.
            StatusCode::CONFLICT => match self.about(id).await {
                Err(ShelfError::NotFound) => return Err(ShelfError::Busy),
                about => about?,
            },
            _ => return Err(refusal(&reply)),
        };
        if entry.sha256.is_none() {
            entry = self.about(id).await?;
        }
        if entry.id != id || entry.size != content.len() as u64 {
            return Err(other("the file on Drive is not the one that was sent"));
        }
        match &entry.sha256 {
            None => Err(other("Drive did not give the checksum of the file")),
            Some(theirs) if *theirs != hash => {
                Err(other("the content on Drive is not the one that was sent"))
            }
            Some(_) => {
                self.known
                    .lock()
                    .unwrap_or_else(PoisonError::into_inner)
                    .insert(entry.id.clone(), hash);
                Ok(entry)
            }
        }
    }

    async fn about(&self, id: &str) -> Result<Entry, ShelfError> {
        let target = format!("{FILES}/{id}?fields={}", encode(FILE_FIELDS));
        parse::<File>(&self.fetch(&target).await?)?.entry()
    }

    async fn send_whole(
        &self,
        about: &str,
        hash: &str,
        content: &[u8],
    ) -> Result<Reply, ShelfError> {
        // No content has its own hash inside, so the boundary cannot be in it.
        let boundary = format!("heimdall_{}", &hash[..48]);
        let mut body = format!(
            "--{boundary}\r\nContent-Type: application/json; charset=UTF-8\r\n\r\n{about}\r\n\
             --{boundary}\r\nContent-Type: application/octet-stream\r\n\r\n"
        )
        .into_bytes();
        body.extend_from_slice(content);
        body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
        self.ask(&Call {
            method: Method::POST,
            target: &format!(
                "{UPLOAD}?uploadType=multipart&fields={}",
                encode(FILE_FIELDS)
            ),
            headers: &[(
                "content-type",
                format!("multipart/related; boundary={boundary}"),
            )],
            body: body.into(),
            limit: JSON_LIMIT,
            time: LONG,
        })
        .await
    }

    async fn send_in_pieces(&self, about: &str, content: &[u8]) -> Result<Reply, ShelfError> {
        // Once more from the start, for a session that Drive forgot.
        for _ in 0..2 {
            let opened = self
                .ask(&Call {
                    method: Method::POST,
                    target: &format!(
                        "{UPLOAD}?uploadType=resumable&fields={}",
                        encode(FILE_FIELDS)
                    ),
                    headers: &[
                        ("content-type", "application/json; charset=UTF-8".to_owned()),
                        (
                            "x-upload-content-type",
                            "application/octet-stream".to_owned(),
                        ),
                        ("x-upload-content-length", content.len().to_string()),
                    ],
                    body: Bytes::copy_from_slice(about.as_bytes()),
                    limit: JSON_LIMIT,
                    time: SHORT,
                })
                .await?;
            if opened.status != StatusCode::OK {
                return Ok(opened);
            }
            let session = opened
                .headers
                .get(LOCATION)
                .and_then(|address| address.to_str().ok())
                .and_then(|address| self.http.target_of(address))
                .ok_or_else(|| other("Drive gave no address for the upload"))?;
            let reply = self.send_pieces(session, content).await?;
            if !matches!(reply.status, StatusCode::NOT_FOUND | StatusCode::GONE) {
                return Ok(reply);
            }
        }
        Err(ShelfError::Busy)
    }

    async fn send_pieces(&self, session: &str, content: &[u8]) -> Result<Reply, ShelfError> {
        let total = content.len();
        let mut start = 0;
        let mut stuck = 0;
        loop {
            let end = total.min(start + self.tuning.piece);
            let piece = Call {
                method: Method::PUT,
                target: session,
                headers: &[(
                    "content-range",
                    format!("bytes {start}-{}/{total}", end - 1),
                )],
                body: Bytes::copy_from_slice(&content[start..end]),
                limit: JSON_LIMIT,
                time: LONG,
            };
            let reply = match self.ask_once(&piece).await? {
                Ok(reply) => reply,
                Err((error, wait)) => {
                    stuck += 1;
                    let wait = wait.unwrap_or_else(|| self.wait(stuck));
                    if stuck == TRIES || wait > LONGEST_WAIT {
                        return Err(error);
                    }
                    sleep(wait).await;
                    // Part of the piece may have arrived, and even all of it.
                    self.ask(&Call {
                        method: Method::PUT,
                        target: session,
                        headers: &[("content-range", format!("bytes */{total}"))],
                        body: Bytes::new(),
                        limit: JSON_LIMIT,
                        time: SHORT,
                    })
                    .await?
                }
            };
            if reply.status != StatusCode::PERMANENT_REDIRECT {
                return Ok(reply);
            }
            let arrived = arrived(&reply)?;
            if arrived >= total || arrived > end {
                return Err(other("Drive says it has more than was sent"));
            }
            if arrived > start {
                stuck = 0;
            } else {
                stuck += 1;
                if stuck >= TRIES {
                    return Err(ShelfError::Busy);
                }
            }
            start = arrived;
        }
    }

    async fn download(&self, id: &str, limit: u64) -> Result<Vec<u8>, ShelfError> {
        check_id(id)?;
        let reply = self
            .ask(&Call {
                method: Method::GET,
                target: &format!("{FILES}/{id}?alt=media"),
                headers: &[],
                body: Bytes::new(),
                limit,
                time: DOWNLOAD,
            })
            .await?;
        let content = expect(reply, StatusCode::OK)?.body;
        let known = self
            .known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned();
        if known.is_some_and(|hash| hash != hex(&Sha256::digest(&content))) {
            return Err(other("the content that arrived is not the one on Drive"));
        }
        Ok(content)
    }

    async fn remove(&self, id: &str) -> Result<(), ShelfError> {
        check_id(id)?;
        let reply = self
            .ask(&Call {
                method: Method::DELETE,
                target: &format!("{FILES}/{id}"),
                headers: &[],
                body: Bytes::new(),
                limit: JSON_LIMIT,
                time: SHORT,
            })
            .await?;
        if !matches!(reply.status, StatusCode::OK | StatusCode::NO_CONTENT) {
            return Err(refusal(&reply));
        }
        self.known
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .remove(id);
        Ok(())
    }
}

impl Shelf for DriveShelf {
    fn list(&self) -> Work<'_, Vec<Entry>> {
        Box::pin(self.list_all())
    }

    fn reserve(&self, count: usize) -> Work<'_, Vec<String>> {
        Box::pin(self.reserve_ids(count))
    }

    fn put<'a>(&'a self, id: &'a str, name: &'a str, content: &'a [u8]) -> Work<'a, Entry> {
        Box::pin(self.create(id, name, content))
    }

    fn get<'a>(&'a self, id: &'a str, limit: u64) -> Work<'a, Vec<u8>> {
        Box::pin(self.download(id, limit))
    }

    fn delete<'a>(&'a self, id: &'a str) -> Work<'a, ()> {
        Box::pin(self.remove(id))
    }
}

fn other(reason: &str) -> ShelfError {
    ShelfError::Other(reason.to_owned())
}

fn expect(reply: Reply, status: StatusCode) -> Result<Reply, ShelfError> {
    if reply.status == status {
        Ok(reply)
    } else {
        Err(refusal(&reply))
    }
}

/// An id goes in the path. The names of folders work as ids too, and deleting one would
/// take every save with it.
fn check_id(id: &str) -> Result<(), ShelfError> {
    let plain = id
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'));
    if plain && (10..=200).contains(&id.len()) && id != FOLDER {
        Ok(())
    } else {
        Err(other("this is not the id of a file"))
    }
}

/// How many bytes of the upload Drive has, from `Range: bytes=0-N`.
fn arrived(reply: &Reply) -> Result<usize, ShelfError> {
    let Some(range) = reply.headers.get(RANGE) else {
        return Ok(0);
    };
    range
        .to_str()
        .ok()
        .and_then(|range| range.strip_prefix("bytes=0-")?.parse::<usize>().ok())
        .and_then(|last| last.checked_add(1))
        .ok_or_else(|| other("Drive gave a range that could not be read"))
}

fn retry_after(reply: &Reply) -> Option<Duration> {
    let seconds = reply.headers.get(RETRY_AFTER)?.to_str().ok()?;
    Some(Duration::from_secs(seconds.trim().parse().ok()?))
}

fn encode(text: &str) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
            encoded.push(char::from(byte));
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

pub(crate) fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}
