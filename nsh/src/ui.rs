//! What the screen shows. What its buttons do is in `live.rs`, or in `scenes.rs` with
//! made-up saves.

use std::time::Duration;

use heimdall_host::Reading;
use heimdall_types::{Comparison, Direction};
use nsh_core::prelude::*;

use crate::clock;
use crate::help::HelpSheet;
use crate::keeping::Keeping;
use crate::pieces::Notice;
use crate::theme::{Palette, Theme};
use heimdall_view::outlook::{Decision, Pick};
use heimdall_view::panel::Panel;

const NOTICE_TIME: Duration = Duration::from_secs(6);
/// Long enough to find the button with a screen reader.
const UNDO_TIME: Duration = Duration::from_secs(20);

#[derive(Clone, Copy)]
pub struct Ui {
    pub theme: Theme,
    pub reading: Signal<Reading>,
    pub panel: Memo<Panel>,
    /// When the saves on the screen were read, for "há 5 min".
    pub now: Signal<u64>,
    pub collapsed: [Signal<bool>; 2],
    /// The save whose sheet shows. It outlives the closing of the sheet.
    pub opened: Signal<Option<String>>,
    pub is_sheet_open: Signal<bool>,
    pub picked: Signal<Option<Pick>>,
    pub is_menu_open: Signal<bool>,
    pub help: HelpSheet,
    #[cfg(feature = "samples")]
    pub scenes: crate::scenes::Scenes,
    /// Whether the list of the other made-up screens shows.
    #[cfg(feature = "samples")]
    pub stages: Signal<bool>,
    pub notice: Signal<Option<Notice>>,
    pub keeping: Keeping,
    /// The whole app: what a button starts must outlive the button.
    owner: Owner,
}

impl Ui {
    pub fn new() -> Self {
        let reading = signal(Reading::default());
        Self {
            theme: Theme(signal(Palette::default())),
            reading,
            panel: computed(move || reading.with(Reading::panel)),
            now: signal(clock::now()),
            collapsed: [signal(false), signal(false)],
            opened: signal(None),
            is_sheet_open: signal(false),
            picked: signal(None),
            is_menu_open: signal(false),
            help: HelpSheet::new(),
            #[cfg(feature = "samples")]
            scenes: crate::scenes::Scenes::new(),
            #[cfg(feature = "samples")]
            stages: signal(false),
            notice: signal(None),
            keeping: Keeping::new(),
            owner: Owner::current(),
        }
    }

    pub fn start(self, work: impl Future<Output = ()> + 'static) {
        self.owner.run(|| {
            spawn(work);
        });
    }

    pub fn open_save(self, id: String) {
        self.picked.set(self.reading.with_untracked(|reading| {
            let outlook = reading.outlook.as_ref()?;
            match outlook.decisions.get(&id)? {
                Decision::Copy(direction) => {
                    Some(Pick::new(outlook.comparison(&id)?.clone(), *direction))
                }
                Decision::Leave => None,
            }
        }));
        self.opened.set(Some(id));
        self.is_sheet_open.set(true);
    }

    pub fn notify(self, text: impl Into<String>, undo: bool) {
        let notice = Notice {
            text: text.into(),
            undo,
        };
        self.notice.set(Some(notice.clone()));
        let time = if undo { UNDO_TIME } else { NOTICE_TIME };
        self.start(async move {
            timer(time).await;
            if self
                .notice
                .with_untracked(|now| now.as_ref() == Some(&notice))
            {
                self.notice.set(None);
            }
        });
    }

    /// `about` is what the sheet showed. If that changed under the finger, it stays open on
    /// the new versions.
    pub fn decide(self, about: &Comparison, decision: Decision) {
        if !self.keep_answer(about, decision) {
            return;
        }
        announce_for_accessibility(match decision {
            Decision::Copy(Direction::Send) => "Vai ser enviado quando você sincronizar",
            Decision::Copy(Direction::Receive) => "Vai ser recebido quando você sincronizar",
            Decision::Leave => "Fica como está",
        });
        self.is_sheet_open.set(false);
    }

    /// The first save that waits for an answer.
    pub fn open_question(self) {
        let question = self.reading.with_untracked(|reading| {
            let questions = reading.outlook.as_ref()?.questions();
            Some(questions.first()?.0.save_id.clone())
        });
        if let Some(id) = question {
            self.open_save(id);
        }
    }
}
