use std::io::{Read, Write};
use std::net::TcpListener;

use aes_gcm::aead::Aead;
use aes_gcm::{Aes128Gcm, KeyInit, Nonce};
use heimdall_adb::{PairError, pair};
use hkdf::Hkdf;
use libadb::keys::rsa::rand_core::OsRng;
use libadb::pairing::{Role, Spake2};
use sha2::Sha256;

use crate::phone::{Serving, Trust, client_key, listen, start_tls};

const CODE: &str = "592781";
const SPAKE2: u8 = 0;
const PEER_INFO: u8 = 1;
const PEER_INFO_BYTES: usize = 8192;

fn packet(kind: u8, payload: &[u8]) -> Vec<u8> {
    let length = u32::try_from(payload.len()).unwrap();
    [&[1, kind][..], &length.to_be_bytes(), payload].concat()
}

/// The pairing window, with [`CODE`] on it. Returns the name of the key it learned.
fn window() -> Serving<Option<String>> {
    listen(|socket| {
        let mut tls = start_tls(socket, Trust::Known);
        let mut hello = [0; 6 + 32];
        tls.read_exact(&mut hello).unwrap();
        let mut password = [0; 64];
        tls.conn
            .export_keying_material(&mut password, b"adb-label\0", None)
            .unwrap();
        let password = [CODE.as_bytes(), &password].concat();
        let names: [&[u8]; 2] = [b"adb pair server\0", b"adb pair client\0"];
        let spake2 = Spake2::new(Role::Bob, names[0], names[1], &password, &mut OsRng);
        tls.write_all(&packet(SPAKE2, spake2.message())).unwrap();

        let shared = spake2.finish(hello[6..].try_into().unwrap()).unwrap();
        let mut key = [0; 16];
        Hkdf::<Sha256>::new(None, &shared[..])
            .expand(b"adb pairing_auth aes-128-gcm key", &mut key)
            .unwrap();
        let cipher = Aes128Gcm::new(&key.into());
        let nonce = Nonce::default();

        let mut about = vec![0; PEER_INFO_BYTES];
        about[0] = 1;
        about[1..5].copy_from_slice(b"guid");
        let sealed = cipher.encrypt(&nonce, &about[..]).unwrap();
        tls.write_all(&packet(PEER_INFO, &sealed)).unwrap();
        tls.flush().unwrap();

        let mut sealed = vec![0; 6 + PEER_INFO_BYTES + 16];
        tls.read_exact(&mut sealed).unwrap();
        let learned = cipher.decrypt(&nonce, &sealed[6..]).ok()?;
        let line = learned[1..].split(|byte| *byte == 0).next().unwrap();
        let line = String::from_utf8(line.to_vec()).unwrap();
        Some(line.rsplit(' ').next().unwrap().into())
    })
}

#[tokio::test]
async fn the_right_code_gives_the_phone_the_key() {
    let (port, serving) = window();
    assert_eq!(pair(port, &client_key(), CODE).await, Ok(()));
    let learned = serving.join().unwrap();
    assert_eq!(learned.as_deref(), Some("Heimdall@este-celular"));
}

#[tokio::test]
async fn a_wrong_code_is_told_apart_and_gives_nothing_away() {
    let (port, serving) = window();
    let refused = pair(port, &client_key(), "000000").await;
    assert_eq!(refused, Err(PairError::WrongCode));
    assert_eq!(serving.join().unwrap(), None);
}

#[tokio::test]
async fn a_code_that_cannot_be_right_costs_no_attempt() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let port = listener.local_addr().unwrap().port();
    for code in ["", "12345", "1234567", "12345a", "１２"] {
        let refused = pair(port, &client_key(), code).await;
        assert_eq!(refused, Err(PairError::WrongCode));
    }
    assert!(listener.accept().is_err());
}

#[tokio::test]
async fn a_window_that_closed_is_no_wrong_code() {
    let (port, _serving) = listen(drop);
    let failed = pair(port, &client_key(), CODE).await;
    assert!(
        matches!(failed, Err(PairError::Unreachable(_))),
        "{failed:?}"
    );
}
