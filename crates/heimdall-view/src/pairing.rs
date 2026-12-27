//! Pairing with the other phone, by a QR code that one shows and the other reads, and
//! undoing it.

use heimdall_types::Peer;

/// A shorter validity than this is a mistake, and renewing it would never end.
const SHORTEST_INVITATION_MS: u64 = 1_000;

pub const TITLE: &str = "Parear os celulares";
pub const MAKING: &str = "Preparando o código";
pub const PICTURE: &str = "QR code deste celular";
pub const SHOW_HINT: &str = "No outro celular, toque em Ler QR";
pub const SCAN_HINT: &str = "Aponte para o QR do outro celular";
pub const OPEN_CAMERA: &str = "Abrir a câmera";
pub const PAIRING: &str = "Pareando";
pub const ANOTHER_CODE: &str = "Mostrar outro código";
/// Title and reason.
pub const EXPIRED: (&str, &str) = ("O código expirou", "Cada código vale por pouco tempo.");
pub const NOT_PAIRED: &str = "O pareamento não terminou";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Show,
    Scan,
}

impl Tab {
    pub fn label(self) -> &'static str {
        match self {
            Self::Show => "Mostrar QR",
            Self::Scan => "Ler QR",
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Scan {
    #[default]
    Idle,
    Running,
    Failed(String),
}

/// What to do when the wait for the other phone ends.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Waited {
    Paired(Peer),
    /// With another code.
    Again,
    Expired,
    Failed(String),
}

/// `valid_ms` is how long the code was good for, and `has_expired` whether that is over.
pub fn after_waiting(
    answer: Result<Option<Peer>, String>,
    has_expired: bool,
    valid_ms: u64,
    is_seen: bool,
) -> Waited {
    match answer {
        Ok(Some(peer)) => Waited::Paired(peer),
        // Nobody is looking at a code that would be renewed in the background.
        _ if has_expired && (!is_seen || valid_ms < SHORTEST_INVITATION_MS) => Waited::Expired,
        _ if has_expired => Waited::Again,
        Ok(None) => Waited::Expired,
        Err(reason) => Waited::Failed(reason),
    }
}

/// An answer got lost, but `now` says that the pairing worked.
pub fn has_worked(before: Option<&Peer>, now: &Peer) -> bool {
    before.is_none_or(|before| before.id != now.id)
}

pub fn replaces(name: &str) -> String {
    format!("O Heimdall pareia com um celular por vez. O {name} deixa de estar pareado.")
}

pub fn paired_with(name: &str) -> String {
    format!("Pareado com o {name}")
}

/// Of the line of the menu.
pub fn menu_label(is_paired: bool) -> &'static str {
    if is_paired {
        "Parear outro celular"
    } else {
        "Parear com o outro celular"
    }
}

pub const UNPAIR: &str = "Desemparelhar";

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Unpairing {
    #[default]
    Asking,
    Running,
    Failed(String),
}

impl Unpairing {
    pub fn text(&self) -> &str {
        match self {
            Self::Failed(reason) => reason,
            Self::Asking | Self::Running => {
                "Os saves e os backups ficam nos dois. Para sincronizar de novo, será preciso \
                 parear."
            }
        }
    }
}

pub fn unpair_label(name: &str) -> String {
    format!("{UNPAIR} o {name}")
}

pub fn unpair_question(name: &str) -> String {
    format!("{}?", unpair_label(name))
}

pub fn unpaired(name: &str) -> String {
    format!("{name} desemparelhado")
}

/// The picture of an invitation, for whoever draws paths and not whole SVG files.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QrPicture {
    /// The side in modules, with the blank margin that scanners need.
    pub side: u16,
    /// Of the dark modules, one unit each.
    pub path: String,
}

impl QrPicture {
    /// `None` when it is not the SVG that Heimdall makes: a code drawn wrong is worse
    /// than none.
    pub fn read(svg: &str) -> Option<Self> {
        let between = |start: &str, end: &str| {
            let (_, rest) = svg.split_once(start)?;
            Some(rest.split_once(end)?.0)
        };
        let side = between("viewBox=\"0 0 ", " ")?.parse().ok()?;
        let path = between("fill=\"#000\" d=\"", "\"")?;
        let is_simple = path.starts_with('M')
            && path
                .chars()
                .all(|c| c.is_ascii_digit() || matches!(c, 'M' | 'h' | 'v' | 'z' | '-' | ' '));
        (side > 0 && is_simple).then(|| Self {
            side,
            path: path.into(),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer(id: &str) -> Peer {
        Peer {
            id: id.into(),
            name: "Moto".into(),
        }
    }

    #[test]
    fn a_code_is_only_renewed_for_someone_looking() {
        let lost = || Err("Motivo.".to_owned());
        let paired = after_waiting(Ok(Some(peer("a"))), true, 60_000, false);
        assert_eq!(paired, Waited::Paired(peer("a")));
        assert_eq!(after_waiting(lost(), true, 60_000, true), Waited::Again);
        assert_eq!(after_waiting(lost(), true, 60_000, false), Waited::Expired);
        assert_eq!(after_waiting(lost(), true, 0, true), Waited::Expired);
        let failed = after_waiting(lost(), false, 60_000, true);
        assert_eq!(failed, Waited::Failed("Motivo.".into()));
    }

    #[test]
    fn only_another_phone_proves_that_a_lost_pairing_worked() {
        assert!(has_worked(None, &peer("a")));
        assert!(has_worked(Some(&peer("a")), &peer("b")));
        assert!(!has_worked(Some(&peer("a")), &peer("a")));
    }

    #[test]
    fn the_picture_is_only_the_one_that_heimdall_makes() {
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 29 29\" role=\"img\">\
                   <path fill=\"#fff\" d=\"M0 0h29v29H0z\"/><path fill=\"#000\" \
                   d=\"M4 4h7v1h-7zM12 4h1v1h-1z\"/></svg>";
        let picture = QrPicture::read(svg).unwrap();
        assert_eq!(picture.side, 29);
        assert_eq!(picture.path, "M4 4h7v1h-7zM12 4h1v1h-1z");
        for other in [
            "",
            "<svg/>",
            &svg.replace("h7v1", "Z&"),
            &svg.replace("0 0 29", "0 0 0"),
        ] {
            assert_eq!(QrPicture::read(other), None, "{other}");
        }
    }
}
