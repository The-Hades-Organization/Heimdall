//! What both versions of a save have in common and what they do not.

use heimdall_types::{Backup, Save};

use crate::outlook::Outlook;
use crate::text::{self, Current, Moment};

pub type Fact = (&'static str, String);

/// The facts that differ, side by side, and the ones that do not.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Facts {
    pub different: Vec<(&'static str, String, String)>,
    pub equal: Vec<Fact>,
}

pub fn compare_facts(here: &[Fact], there: &[Fact]) -> Facts {
    const UNKNOWN: &str = "Desconhecido";
    let find = |facts: &[Fact], name| {
        facts
            .iter()
            .find(|(n, _)| *n == name)
            .map_or_else(|| UNKNOWN.to_owned(), |(_, value)| value.clone())
    };
    let mut names: Vec<&'static str> = here.iter().map(|(name, _)| *name).collect();
    for (name, _) in there {
        if !names.contains(name) {
            names.push(name);
        }
    }
    let mut facts = Facts::default();
    for name in names {
        let (here, there) = (find(here, name), find(there, name));
        if here == there {
            facts.equal.push((name, here));
        } else {
            facts.different.push((name, here, there));
        }
    }
    facts
}

pub fn equal_line(equal: &[Fact]) -> Option<String> {
    let facts: Vec<String> = equal
        .iter()
        .map(|(name, value)| format!("{} {}", name.to_lowercase(), value.to_lowercase()))
        .collect();
    (!facts.is_empty()).then(|| format!("Igual nos dois: {}", facts.join(", ")))
}

/// `moment_of` converts to the time zone of the phone.
pub fn undo_question(
    backup: Option<&Backup>,
    save: &Save,
    now: Moment,
    moment_of: impl Fn(u64) -> Moment,
) -> String {
    match backup {
        Some(backup) => {
            text::restore_question(backup, moment_of(backup.created_at), now, Current::Present)
        }
        None => format!(
            "Volta para a versão que estava neste celular. A versão atual vira backup. Deixe o {} fechado.",
            save.game.name()
        ),
    }
}

/// A repeated name and kind only differ by the file.
pub fn file_note(outlook: Option<&Outlook>, save: &Save, others: &[Save]) -> Option<String> {
    let repeated = |other: &Save| {
        other.id != save.id
            && other.game == save.game
            && other.name == save.name
            && other.kind == save.kind
    };
    let there = outlook.map_or_else(Vec::new, |o| o.only_there(save.game));
    let file = save.id.rsplit('/').next()?;
    others
        .iter()
        .chain(&there)
        .any(repeated)
        .then(|| format!("Arquivo {file}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_what_differs_goes_side_by_side() {
        let here = [("Dia", "14 do outono".to_owned()), ("Ano", "2".to_owned())];
        let there = [("Dia", "11 do outono".to_owned()), ("Ano", "2".to_owned())];
        let facts = compare_facts(&here, &there);
        assert_eq!(
            facts.different,
            [("Dia", "14 do outono".to_owned(), "11 do outono".to_owned())]
        );
        assert_eq!(
            equal_line(&facts.equal).as_deref(),
            Some("Igual nos dois: ano 2")
        );
    }

    #[test]
    fn a_fact_missing_on_one_side_is_unknown() {
        let there = [("Tempo jogado", "2 h 05 min".to_owned())];
        let facts = compare_facts(&[], &there);
        assert_eq!(facts.different[0].1, "Desconhecido");
        assert_eq!(equal_line(&facts.equal), None);
    }
}
