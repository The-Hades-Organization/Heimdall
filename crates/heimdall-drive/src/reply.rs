//! What the answers of Drive mean.

use heimdall_cloud::{Entry, ShelfError};
use hyper::StatusCode;
use serde::Deserialize;
use serde::de::DeserializeOwned;

use crate::http::Reply;

pub const FILE_FIELDS: &str = "id,name,size,sha256Checksum,createdTime";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct File {
    pub id: String,
    name: String,
    /// Drive writes 64-bit numbers as text.
    size: String,
    sha256_checksum: Option<String>,
    created_time: String,
}

impl File {
    pub fn entry(self) -> Result<Entry, ShelfError> {
        let size = self.size.parse().map_err(|_| unclear("a size"))?;
        let created_ms = millis(&self.created_time).ok_or_else(|| unclear("a date"))?;
        Ok(Entry {
            id: self.id,
            name: self.name,
            size,
            sha256: self.sha256_checksum.map(|hash| hash.to_ascii_lowercase()),
            created_ms,
        })
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page {
    pub files: Vec<File>,
    pub next_page_token: Option<String>,
    #[serde(default)]
    pub incomplete_search: bool,
}

#[derive(Deserialize)]
pub struct Ids {
    pub ids: Vec<String>,
}

pub fn parse<T: DeserializeOwned>(reply: &Reply) -> Result<T, ShelfError> {
    // The error of serde may quote the answer, which has names.
    serde_json::from_slice(&reply.body).map_err(|_| unclear("an answer"))
}

fn unclear(what: &str) -> ShelfError {
    ShelfError::Other(format!("Drive gave {what} that could not be read"))
}

#[derive(Default, Deserialize)]
struct Refusal {
    #[serde(default)]
    error: Detail,
}

#[derive(Default, Deserialize)]
struct Detail {
    #[serde(default)]
    errors: Vec<Reason>,
    #[serde(default)]
    details: Vec<Reason>,
}

#[derive(Deserialize)]
struct Reason {
    #[serde(default)]
    reason: String,
}

fn reasons(reply: &Reply) -> Vec<String> {
    let Refusal { error } = serde_json::from_slice(&reply.body).unwrap_or_default();
    let all = error.errors.into_iter().chain(error.details);
    all.map(|one| one.reason)
        .filter(|reason| !reason.is_empty())
        .collect()
}

/// Worth asking again in a moment.
pub fn passing(reply: &Reply) -> bool {
    let status = reply.status;
    status.is_server_error()
        || status == StatusCode::TOO_MANY_REQUESTS
        || status == StatusCode::REQUEST_TIMEOUT
        || (status == StatusCode::FORBIDDEN
            && reasons(reply).iter().any(|reason| {
                matches!(
                    reason.as_str(),
                    "rateLimitExceeded" | "userRateLimitExceeded" | "RATE_LIMIT_EXCEEDED"
                )
            }))
}

/// The error of an answer that is not the expected one, whatever its status.
pub fn refusal(reply: &Reply) -> ShelfError {
    if passing(reply) {
        return ShelfError::Busy;
    }
    match reply.status {
        StatusCode::UNAUTHORIZED => return ShelfError::NeedsPerson,
        StatusCode::NOT_FOUND => return ShelfError::NotFound,
        _ => {}
    }
    let reasons = reasons(reply);
    if reply.status == StatusCode::FORBIDDEN {
        for reason in &reasons {
            match reason.as_str() {
                "storageQuotaExceeded" => return ShelfError::Full,
                "dailyLimitExceeded" => return ShelfError::Busy,
                "insufficientPermissions" | "ACCESS_TOKEN_SCOPE_INSUFFICIENT" | "authError" => {
                    return ShelfError::NeedsPerson;
                }
                "accessNotConfigured" | "SERVICE_DISABLED" => {
                    return ShelfError::Other(
                        "the Drive API is not enabled in the Google project of the app".to_owned(),
                    );
                }
                _ => {}
            }
        }
    }
    // Only something with the look of a code goes to the log.
    let reason = reasons
        .iter()
        .find(|reason| {
            reason.len() <= 60
                && reason
                    .bytes()
                    .all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
        })
        .map_or("no reason", String::as_str);
    ShelfError::Other(format!(
        "Drive answered {} ({reason})",
        reply.status.as_u16()
    ))
}

/// Milliseconds since 1970 of a date like `2026-12-27T11:30:00.123Z`, the form of Drive.
fn millis(date: &str) -> Option<u64> {
    let (day, time) = date.strip_suffix('Z')?.split_once('T')?;
    let (time, fraction) = time.split_once('.').unwrap_or((time, "0"));
    let [year, month, day] = numbers(day, '-')?;
    let [hour, minute, second] = numbers(time, ':')?;
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || hour > 23
        || minute > 59
        || second > 60
        || fraction.is_empty()
        || !fraction.bytes().all(|byte| byte.is_ascii_digit())
    {
        return None;
    }
    // The year starts in March here, so that the leap day is the last one.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = year * 365 + year / 4 - year / 100 + year / 400 + (month * 153 + 2) / 5 + day - 1;
    let days = days.checked_sub(719_468)?;
    let seconds = ((days * 24 + hour) * 60 + minute) * 60 + second;
    let millis: u64 = format!("{fraction:0<3}")[..3].parse().ok()?;
    Some(seconds * 1000 + millis)
}

fn numbers(text: &str, separator: char) -> Option<[u64; 3]> {
    let mut parts = text.split(separator).map(|part| part.parse().ok());
    let all = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(all)
}

#[cfg(test)]
mod tests {
    use super::millis;

    #[test]
    fn dates() {
        assert_eq!(millis("1970-01-01T00:00:00.000Z"), Some(0));
        assert_eq!(millis("2000-02-29T00:00:00Z"), Some(951_782_400_000));
        assert_eq!(millis("2026-12-27T11:30:00.123Z"), Some(1_798_371_000_123));
        for wrong in [
            "",
            "2026-12-27",
            "2026-13-01T00:00:00Z",
            "2026-12-27T11:30:00+03:00",
        ] {
            assert_eq!(millis(wrong), None);
        }
    }
}
