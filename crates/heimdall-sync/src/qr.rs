//! The invitation as text and as a picture.

use std::fmt::Write;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};

use qrcode::{Color, EcLevel, QrCode};

use crate::hex;
use crate::store::Key;

/// Names the format too: a new one gets a new number.
const PREFIX: &str = "HEIMDALL1:";

/// Few enough for a code that is easy to scan.
const MAX_ADDRESSES: usize = 4;

/// Blank modules that scanners need around the code.
const MARGIN: usize = 4;

#[derive(Clone, Debug, PartialEq)]
pub struct Ticket {
    pub key: Key,
    pub secret: Key,
    pub addresses: Vec<SocketAddr>,
}

impl Ticket {
    /// Leaves out the addresses that the other phone could never use.
    pub fn new(key: Key, secret: Key, addresses: Vec<IpAddr>, port: u16) -> Option<Self> {
        let addresses: Vec<_> = addresses
            .into_iter()
            .filter(is_reachable)
            .take(MAX_ADDRESSES)
            .map(|address| SocketAddr::new(address, port))
            .collect();
        (!addresses.is_empty()).then_some(Self {
            key,
            secret,
            addresses,
        })
    }

    /// Upper case hexadecimal takes as few modules as base64 in a QR code.
    pub fn text(&self) -> String {
        let mut bytes = Vec::from(self.key);
        bytes.extend(self.secret);
        for address in &self.addresses {
            match address.ip() {
                IpAddr::V4(ip) => {
                    bytes.push(4);
                    bytes.extend(ip.octets());
                }
                IpAddr::V6(ip) => {
                    bytes.push(6);
                    bytes.extend(ip.octets());
                }
            }
            bytes.extend(address.port().to_be_bytes());
        }
        format!("{PREFIX}{}", hex::encode(&bytes).to_uppercase())
    }

    pub fn parse(text: &str) -> Option<Self> {
        const MAX_TEXT: usize = 512;
        let text = text.trim();
        if text.len() > MAX_TEXT {
            return None;
        }
        let bytes = hex::decode(text.strip_prefix(PREFIX)?)?;
        let (key, rest) = bytes.split_first_chunk()?;
        let (secret, mut rest) = rest.split_first_chunk()?;
        let mut addresses = Vec::new();
        while let Some((kind, after)) = rest.split_first() {
            let (ip, after) = match kind {
                4 => {
                    let (octets, after) = after.split_first_chunk::<4>()?;
                    (IpAddr::V4(Ipv4Addr::from(*octets)), after)
                }
                6 => {
                    let (octets, after) = after.split_first_chunk::<16>()?;
                    (IpAddr::V6(Ipv6Addr::from(*octets)), after)
                }
                _ => return None,
            };
            let (port, after) = after.split_first_chunk()?;
            addresses.push(SocketAddr::new(ip, u16::from_be_bytes(*port)));
            rest = after;
        }
        let is_valid = (1..=MAX_ADDRESSES).contains(&addresses.len())
            && addresses
                .iter()
                .all(|address| address.port() != 0 && is_reachable(&address.ip()));
        is_valid.then_some(Self {
            key: *key,
            secret: *secret,
            addresses,
        })
    }
}

/// A link-local IPv6 address only means something with the interface it is on,
/// which another phone cannot know.
pub fn is_reachable(address: &IpAddr) -> bool {
    let is_link_local = matches!(address, IpAddr::V6(ip) if ip.is_unicast_link_local());
    !(is_link_local || address.is_unspecified() || address.is_multicast())
}

/// Black on white in any theme, or some scanners fail.
pub fn svg(text: &str) -> Option<String> {
    let code = QrCode::with_error_correction_level(text, EcLevel::M).ok()?;
    let width = code.width();
    let side = width + 2 * MARGIN;
    let mut path = String::new();
    for (y, row) in code.to_colors().chunks(width).enumerate() {
        let mut x = 0;
        for run in row.chunk_by(|a, b| a == b) {
            if run[0] == Color::Dark {
                let (left, top, length) = (x + MARGIN, y + MARGIN, run.len());
                write!(path, "M{left} {top}h{length}v1h-{length}z").ok()?;
            }
            x += run.len();
        }
    }
    Some(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {side} {side}\" role=\"img\" \
         aria-label=\"Código de pareamento\" shape-rendering=\"crispEdges\">\
         <path fill=\"#fff\" d=\"M0 0h{side}v{side}H0z\"/><path fill=\"#000\" d=\"{path}\"/></svg>"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ticket() -> Ticket {
        let addresses = vec!["192.168.0.7".parse().unwrap(), "fd00::7".parse().unwrap()];
        Ticket::new([1; 32], [2; 32], addresses, 4321).unwrap()
    }

    #[test]
    fn the_text_says_everything_back() {
        assert_eq!(Ticket::parse(&ticket().text()), Some(ticket()));
    }

    #[test]
    fn anything_else_is_not_an_invitation() {
        let text = ticket().text();
        let no_address = &text[..PREFIX.len() + 128];
        let endless = format!("{text}{}", "0".repeat(1000));
        let zero_port = no_address.to_owned() + "04C0A800070000";
        for bad in [
            "",
            "https://example.com",
            PREFIX,
            &text[..text.len() - 2],
            no_address,
            &endless,
            &zero_port,
        ] {
            assert_eq!(Ticket::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn useless_addresses_stay_out() {
        let only = |address: &str| {
            Ticket::new([1; 32], [2; 32], vec![address.parse().unwrap()], 1).is_some()
        };
        assert!(only("10.0.0.1"));
        assert!(!only("fe80::1"));
        assert!(!only("0.0.0.0"));
    }

    #[test]
    fn the_picture_matches_the_code_and_keeps_the_margin() {
        let text = ticket().text();
        let code = QrCode::with_error_correction_level(&text, EcLevel::M).unwrap();
        let svg = svg(&text).unwrap();
        let side = code.width() + 2 * MARGIN;
        assert!(svg.contains(&format!("viewBox=\"0 0 {side} {side}\"")));

        let path = svg.split("fill=\"#000\" d=\"M").nth(1).unwrap();
        let path = path.split("z\"").next().unwrap();
        let mut dark = vec![false; code.width() * code.width()];
        for run in path.split("zM") {
            let (position, rest) = run.split_once('h').unwrap();
            let (x, y) = position.split_once(' ').unwrap();
            let (x, y): (usize, usize) = (x.parse().unwrap(), y.parse().unwrap());
            let length: usize = rest.split('v').next().unwrap().parse().unwrap();
            let start = (y - MARGIN) * code.width() + x - MARGIN;
            dark[start..start + length].fill(true);
        }
        let expected: Vec<_> = code.to_colors().iter().map(|c| *c == Color::Dark).collect();
        assert_eq!(dark, expected);
    }
}
