//! How the app and the program with the shell uid talk: one request as the only
//! argument, one reply in the standard output.

use heimdall_types::Request;

/// In hexadecimal, as it travels. Far above any request with two ids.
pub const MAX_REQUEST_BYTES: usize = 32 * 1024;
/// Thousands of saves and backups, and still nothing for a phone to hold.
pub const MAX_REPLY_BYTES: usize = 4 * 1024 * 1024;

/// The request as lowercase hexadecimal, so that no name in it means anything to a shell.
pub fn encode(request: &Request) -> String {
    let json = serde_json::to_vec(request).expect("a request has only text");
    json.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// `None` for anything [`encode`] does not write.
pub fn decode(argument: &[u8]) -> Option<Request> {
    if argument.len() > MAX_REQUEST_BYTES {
        return None;
    }
    let (pairs, []) = argument.as_chunks::<2>() else {
        return None;
    };
    let json: Option<Vec<u8>> = pairs
        .iter()
        .map(|[high, low]| Some(digit(*high)? << 4 | digit(*low)?))
        .collect();
    serde_json::from_slice(&json?).ok()
}

fn digit(byte: u8) -> Option<u8> {
    match byte {
        b'0'..=b'9' => Some(byte - b'0'),
        b'a'..=b'f' => Some(byte - b'a' + 10),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_request_crosses_the_shell_as_hexadecimal() {
        let request = Request::Install {
            save_id: "terraria/Worlds/'; id 🌳.wld".into(),
            parcel_id: "1".into(),
            expected: None,
        };
        let argument = encode(&request);
        assert!(argument.bytes().all(|b| digit(b).is_some()));
        assert_eq!(decode(argument.as_bytes()), Some(request));
    }

    #[test]
    fn what_is_not_a_request_is_refused() {
        let encoded = encode(&Request::Catalog);
        let odd = &encoded[1..];
        for argument in ["", "zz", "0", odd, &encoded.to_uppercase(), "7b7d", "ff"] {
            assert_eq!(decode(argument.as_bytes()), None, "{argument}");
        }
    }

    #[test]
    fn the_size_of_a_request_is_limited() {
        let request = |length| {
            encode(&Request::Stage {
                save_id: "a".repeat(length),
            })
        };
        let room = (MAX_REQUEST_BYTES - request(0).len()) / 2;
        assert!(decode(request(room).as_bytes()).is_some());
        assert!(decode(request(room + 1).as_bytes()).is_none());
    }
}
