//! The saves, through the program that this phone runs for Heimdall with the shell uid.

use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use heimdall_adb::{Command, Doubt, Limits, Obstacle, RunError};
use heimdall_privileged::wire::{self, MAX_REPLY_BYTES, MAX_REQUEST_BYTES};
use heimdall_types::Request;
use tokio::sync::OnceCell;
use tokio::time::{Instant, timeout, timeout_at};

const _: () = assert!(MAX_REQUEST_BYTES <= heimdall_adb::MAX_ARGUMENT_BYTES);

/// The first screen waits for this check.
const CHECK_LIMIT: Duration = Duration::from_secs(8);

const FORGOTTEN: &str = "Este celular não reconhece mais o Heimdall. Pareie de novo e repita.";
const NO_CONNECTION: &str = "O Heimdall não conseguiu se conectar a este celular. \
     Ligue o Wi-Fi e a Depuração por Wi-Fi e tente de novo.";
const NO_PROGRAM: &str =
    "A instalação do Heimdall está incompleta. Instale o app de novo e repita.";

/// Why there is no answer from the program. Both are ready for the person to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Failure {
    /// It never began, so nothing changed.
    NotStarted(String),
    /// It may have done its work, or be doing it still.
    Unsure(String),
}

impl From<Failure> for String {
    fn from(failure: Failure) -> Self {
        match failure {
            Failure::NotStarted(message) | Failure::Unsure(message) => message,
        }
    }
}

/// How long a request may take, and what the person reads when it goes wrong.
struct Terms {
    time: Duration,
    took_too_long: &'static str,
    unconfirmed: &'static str,
}

/// Like the one below, limits only the wait: the program goes on with what it began, unless
/// Wireless debugging goes off, which may kill it. The next request then recovers the save.
/// The first request after an update may move hundreds of megabytes of old backups.
const READ_LIMIT: Duration = Duration::from_secs(120);
const REPLACE_LIMIT: Duration = Duration::from_secs(180);
/// To find the phone and connect to it, before the limits above start to count.
const CONNECTION_SLACK: Duration = Duration::from_secs(30);
const _: () = assert!(
    heimdall_sync::CALL_LIMIT.as_secs() > REPLACE_LIMIT.as_secs() + CONNECTION_SLACK.as_secs()
);
const READ_FAILED: &str = "O acesso aos saves falhou no meio. \
     Tente de novo; se continuar, reinicie o celular.";

const SAVES: Terms = Terms {
    time: READ_LIMIT,
    took_too_long: "A leitura dos saves demorou demais. Depois de uma atualização, o Heimdall pode \
         estar mudando os backups de pasta. Espere um minuto e tente de novo.",
    unconfirmed: READ_FAILED,
};
const BACKUPS: Terms = Terms {
    time: READ_LIMIT,
    took_too_long: "A leitura dos backups demorou demais. Depois de uma atualização, o Heimdall \
         pode estar mudando os backups de pasta. Espere um minuto e tente de novo.",
    unconfirmed: READ_FAILED,
};
const CATALOG: Terms = Terms {
    time: READ_LIMIT,
    took_too_long: "A comparação dos saves demorou demais. Depois de uma atualização, o Heimdall \
         pode estar mudando os backups de pasta. Espere um minuto e tente de novo.",
    unconfirmed: READ_FAILED,
};
const STAGE: Terms = Terms {
    time: READ_LIMIT,
    took_too_long: "A preparação do save para envio demorou demais. \
         Espere um minuto e tente de novo.",
    unconfirmed: "A preparação do save para envio parou no meio. \
         Tente de novo.",
};
const RESTORE: Terms = Terms {
    time: REPLACE_LIMIT,
    took_too_long: "A restauração está demorando mais que o normal e pode ainda estar em \
         andamento. Espere um minuto e confira o save na lista antes de abrir o jogo.",
    unconfirmed: "O Heimdall não conseguiu confirmar se a restauração terminou. \
         Com o Wi-Fi ligado, confira o save na lista antes de abrir o jogo.",
};
const ACCEPT: Terms = Terms {
    time: REPLACE_LIMIT,
    took_too_long: "A cópia do save está demorando mais que o normal e pode ainda estar em \
         andamento. Espere um minuto e atualize a lista.",
    unconfirmed: "O Heimdall não conseguiu confirmar se terminou. \
         Com o Wi-Fi ligado, atualize a lista e confira se o aviso continua.",
};
const INSTALL: Terms = Terms {
    time: REPLACE_LIMIT,
    took_too_long: "A gravação do save está demorando mais que o normal e pode ainda estar em \
         andamento. Espere um minuto e confira o save na lista antes de abrir o jogo.",
    unconfirmed: "O Heimdall não conseguiu confirmar se a gravação do save terminou. \
         Com o Wi-Fi ligado, confira o save na lista antes de abrir o jogo.",
};

const CLOSE: Terms = Terms {
    time: Duration::from_secs(20),
    took_too_long: "O jogo demorou demais para fechar.",
    unconfirmed: "O Heimdall não conseguiu confirmar se o jogo fechou.",
};

/// How long a game waits to be closed. After that the person is back to playing, and was
/// told that it did not close: shorter than the wait of any interface, with what follows.
const CLOSE_PATIENCE: Duration = Duration::from_secs(60);
const CLOSE_EXPIRED: &str = "O Heimdall estava ocupado e não chegou a pedir. \
     Espere um pouco e tente de novo.";
const CLOSE_DURING_COPY: &str = "Uma cópia de saves está em andamento. Espere a cópia terminar.";

fn terms(request: &Request) -> &'static Terms {
    match request {
        Request::ReadSaves => &SAVES,
        Request::Backups => &BACKUPS,
        Request::Catalog | Request::Survey => &CATALOG,
        Request::Stage { .. } | Request::StageUnless { .. } | Request::Prepare { .. } => &STAGE,
        Request::Restore { .. } => &RESTORE,
        Request::Accept { .. } => &ACCEPT,
        Request::Install { .. } => &INSTALL,
        Request::CloseGame { .. } => &CLOSE,
    }
}

/// What to do once connected.
#[derive(Debug)]
pub enum Errand {
    /// Only see that the phone answers.
    Knock,
    Run(Command, Limits),
    /// Closes a game, unless a copy goes on or it is already too late to begin.
    Close(Command, Limits, Instant),
    /// Let the app turn on Wireless debugging by itself.
    Grant,
}

/// This phone, already paired. The texts of the errors are for the person.
pub trait Door {
    /// Path of the program.
    async fn program(&self) -> Result<String, String>;
    /// Folders the program shares with the app, which only the app can make.
    async fn make_boxes(&self) -> Result<(), String>;
    /// `None` when Wireless debugging is off or did not show up in time.
    async fn find_port(&self) -> Result<Option<u16>, String>;
    /// Turns on Wireless debugging, if Android lets it.
    async fn turn_on(&self) -> bool;
    async fn attempt(&self, port: u16, errand: &Errand) -> Result<String, RunError>;
    /// Whether saves are being copied, by either phone.
    fn is_copying(&self) -> bool;
}

/// One run at a time: whoever asks during one gets its result.
struct Shared<T>(Mutex<Arc<OnceCell<T>>>);

impl<T> Default for Shared<T> {
    fn default() -> Self {
        Self(Mutex::default())
    }
}

impl<T: Clone> Shared<T> {
    /// If the caller doing the work gives up, another one waiting does its own.
    async fn get(&self, work: impl Future<Output = T>) -> T {
        let run = {
            let mut latest = self.0.lock().unwrap_or_else(PoisonError::into_inner);
            if latest.initialized() {
                *latest = Arc::default();
            }
            Arc::clone(&latest)
        };
        run.get_or_init(|| work).await.clone()
    }

    fn forget(&self) {
        *self.0.lock().unwrap_or_else(PoisonError::into_inner) = Arc::default();
    }
}

type Answer = Result<String, Failure>;

#[derive(Default)]
pub struct Access {
    /// Changes when Wireless debugging is turned on again.
    last_port: Mutex<Option<u16>>,
    saves: Shared<Answer>,
    backups: Shared<Answer>,
    catalog: Shared<Answer>,
    check: Shared<bool>,
    /// The program refuses to replace a save while it replaces another.
    writing: tokio::sync::Mutex<()>,
}

/// A reading that began before a write ended may show the old save.
struct Outdated<'a>(&'a Access);

impl Drop for Outdated<'_> {
    fn drop(&mut self) {
        let Access {
            saves,
            backups,
            catalog,
            ..
        } = self.0;
        for readings in [saves, backups, catalog] {
            readings.forget();
        }
    }
}

impl Access {
    /// JSON of the `Reply` that [`Request`] promises.
    pub async fn ask(&self, door: &impl Door, request: &Request) -> Answer {
        match request {
            Request::ReadSaves => self.saves.get(self.run(door, request)).await,
            Request::Backups => self.backups.get(self.run(door, request)).await,
            Request::Catalog => self.catalog.get(self.run(door, request)).await,
            // Nothing in the app asks for this.
            Request::Survey => self.run(door, request).await,
            Request::Stage { .. } | Request::StageUnless { .. } | Request::Prepare { .. } => {
                let _turn = self.writing.lock().await;
                self.run(door, request).await
            }
            // A game may save while it closes.
            Request::Restore { .. } | Request::Accept { .. } | Request::Install { .. } => {
                let _turn = self.writing.lock().await;
                let _outdated = Outdated(self);
                self.run(door, request).await
            }
            Request::CloseGame { .. } => {
                let latest = Instant::now() + CLOSE_PATIENCE;
                let Ok(_turn) = timeout_at(latest, self.writing.lock()).await else {
                    return Err(Failure::NotStarted(CLOSE_EXPIRED.into()));
                };
                let _outdated = Outdated(self);
                self.run_until(door, request, Some(latest)).await
            }
        }
    }

    /// Whether the phone answers now. May turn on Wireless debugging.
    pub async fn check(&self, door: &impl Door) -> bool {
        let check = async {
            self.reach(door, &Errand::Knock)
                .await
                .inspect_err(|error| eprintln!("access: check: {error:?}"))
                .is_ok()
        };
        timeout(CHECK_LIMIT, self.check.get(check))
            .await
            .unwrap_or(false)
    }

    /// The error is for the log: nobody asked for this.
    pub async fn grant(&self, door: &impl Door) -> Result<(), String> {
        let granted = self.reach(door, &Errand::Grant).await;
        granted.map(drop).map_err(|error| format!("{error:?}"))
    }

    async fn run(&self, door: &impl Door, request: &Request) -> Answer {
        self.run_until(door, request, None).await
    }

    /// `latest` is until when a game may be closed.
    async fn run_until(
        &self,
        door: &impl Door,
        request: &Request,
        latest: Option<Instant>,
    ) -> Answer {
        let needs_boxes = match request {
            Request::Catalog
            | Request::Stage { .. }
            | Request::StageUnless { .. }
            | Request::Prepare { .. }
            | Request::Install { .. } => true,
            Request::ReadSaves
            | Request::Survey
            | Request::Backups
            | Request::Restore { .. }
            | Request::Accept { .. }
            | Request::CloseGame { .. } => false,
        };
        if needs_boxes {
            door.make_boxes().await.map_err(Failure::NotStarted)?;
        }
        let program = door.program().await.map_err(Failure::NotStarted)?;
        let command = Command::program(&program, &wire::encode(request)).map_err(|error| {
            eprintln!("access: {program}: {error}");
            Failure::NotStarted(NO_PROGRAM.into())
        })?;
        let terms = terms(request);
        let limits = Limits {
            time: terms.time,
            stdout: MAX_REPLY_BYTES,
        };
        let errand = match latest {
            Some(latest) => Errand::Close(command, limits, latest),
            None => Errand::Run(command, limits),
        };
        let ended = self.reach(door, &errand).await;
        ended.map_err(|error| match error {
            Unreached::NotStarted(message) => Failure::NotStarted(message),
            Unreached::Unsure(Doubt::TimedOut) => Failure::Unsure(terms.took_too_long.into()),
            Unreached::Unsure(Doubt::TooLarge | Doubt::Unclear(_)) => {
                Failure::Unsure(terms.unconfirmed.into())
            }
        })
    }

    /// Tries the last port, then the one Android announces, then turns on Wireless
    /// debugging. Moves on only while it is sure that nothing began.
    async fn reach(&self, door: &impl Door, errand: &Errand) -> Result<String, Unreached> {
        if let Some(port) = self.port()
            && let Some(ended) = self.attempt(door, port, errand).await
        {
            return ended;
        }
        if let Some(ended) = self.seek(door, errand).await {
            return ended;
        }
        if door.turn_on().await
            && let Some(ended) = self.seek(door, errand).await
        {
            return ended;
        }
        Err(Unreached::NotStarted(NO_CONNECTION.into()))
    }

    /// `None` when there is no port, or nobody at it.
    async fn seek(&self, door: &impl Door, errand: &Errand) -> Option<Result<String, Unreached>> {
        match door.find_port().await {
            Ok(port) => self.attempt(door, port?, errand).await,
            Err(message) => Some(Err(Unreached::NotStarted(message))),
        }
    }

    /// `None` when nobody answered at the port.
    async fn attempt(
        &self,
        door: &impl Door,
        port: u16,
        errand: &Errand,
    ) -> Option<Result<String, Unreached>> {
        if let Errand::Close(_, _, latest) = errand {
            let refusal = if door.is_copying() {
                Some(CLOSE_DURING_COPY)
            } else {
                (Instant::now() >= *latest).then_some(CLOSE_EXPIRED)
            };
            if let Some(refusal) = refusal {
                return Some(Err(Unreached::NotStarted(refusal.into())));
            }
        }
        let ended = door.attempt(port, errand).await;
        if let Err(error) = &ended {
            eprintln!("access: port {port}: {error}");
        }
        let ended = match ended {
            Err(RunError::NotStarted(Obstacle::Unreachable(_))) => {
                self.keep_port(None);
                return None;
            }
            Err(RunError::NotStarted(Obstacle::KeyRefused)) => {
                Err(Unreached::NotStarted(FORGOTTEN.into()))
            }
            Err(RunError::NotStarted(Obstacle::CannotRun(_))) => {
                Err(Unreached::NotStarted(NO_PROGRAM.into()))
            }
            Err(RunError::Unsure(doubt)) => Err(Unreached::Unsure(doubt)),
            Ok(output) => Ok(output),
        };
        self.keep_port(Some(port));
        Some(ended)
    }

    fn port(&self) -> Option<u16> {
        *self
            .last_port
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
    }

    fn keep_port(&self, port: Option<u16>) {
        *self
            .last_port
            .lock()
            .unwrap_or_else(PoisonError::into_inner) = port;
    }
}

#[derive(Debug)]
enum Unreached {
    /// Ready for the person to read.
    NotStarted(String),
    Unsure(Doubt),
}

#[cfg(test)]
mod tests {
    use std::cell::{Cell, RefCell};

    use tokio::time::sleep;

    use super::*;

    const WORK: Duration = Duration::from_secs(1);

    /// A phone whose port may change, with Wireless debugging on or off.
    #[derive(Default)]
    struct Fake {
        /// `None` while Wireless debugging is off.
        open: Cell<Option<u16>>,
        /// The port it gets when the app turns it on.
        opens_at: Option<u16>,
        failure: Option<RunError>,
        /// Android does not let the app look for the port.
        is_blind: bool,
        calls: RefCell<Vec<String>>,
        running: Cell<u32>,
        ran_together: Cell<bool>,
        is_copying: Cell<bool>,
    }

    impl Fake {
        fn at(port: u16) -> Self {
            Self {
                open: Cell::new(Some(port)),
                ..Self::default()
            }
        }

        fn note(&self, call: impl Into<String>) {
            self.calls.borrow_mut().push(call.into());
        }

        fn take_calls(&self) -> Vec<String> {
            self.calls.take()
        }
    }

    impl Door for Fake {
        fn is_copying(&self) -> bool {
            self.is_copying.get()
        }

        async fn program(&self) -> Result<String, String> {
            Ok("/data/app/program.so".into())
        }

        async fn make_boxes(&self) -> Result<(), String> {
            self.note("boxes");
            Ok(())
        }

        async fn find_port(&self) -> Result<Option<u16>, String> {
            self.note("find");
            if self.is_blind {
                return Err("permission".into());
            }
            Ok(self.open.get())
        }

        async fn turn_on(&self) -> bool {
            self.note("turn on");
            self.open.set(self.opens_at);
            self.opens_at.is_some()
        }

        async fn attempt(&self, port: u16, _: &Errand) -> Result<String, RunError> {
            self.note(format!("try {port}"));
            if self.open.get() != Some(port) {
                let nobody = Obstacle::Unreachable("refused".into());
                return Err(RunError::NotStarted(nobody));
            }
            self.running.set(self.running.get() + 1);
            if self.running.get() > 1 {
                self.ran_together.set(true);
            }
            sleep(WORK).await;
            self.running.set(self.running.get() - 1);
            match &self.failure {
                Some(failure) => Err(failure.clone()),
                None => Ok("answer".into()),
            }
        }
    }

    fn restore() -> Request {
        Request::Restore {
            backup_id: "1".into(),
        }
    }

    fn accept() -> Request {
        Request::Accept {
            save_id: "a".into(),
        }
    }

    fn install() -> Request {
        Request::Install {
            save_id: "a".into(),
            parcel_id: "1".into(),
            expected: None,
        }
    }

    fn stage() -> Request {
        Request::Stage {
            save_id: "a".into(),
        }
    }

    #[tokio::test(start_paused = true)]
    async fn the_port_is_looked_for_only_when_the_last_one_fails() {
        let (access, phone) = (Access::default(), Fake::at(40_001));
        for _ in 0..2 {
            assert!(access.check(&phone).await);
        }
        assert_eq!(phone.take_calls(), ["find", "try 40001", "try 40001"]);

        phone.open.set(Some(40_002));
        assert!(access.check(&phone).await);
        assert_eq!(phone.take_calls(), ["try 40001", "find", "try 40002"]);
    }

    #[tokio::test(start_paused = true)]
    async fn wireless_debugging_is_turned_on_when_nobody_answers() {
        let phone = Fake {
            opens_at: Some(40_003),
            ..Fake::default()
        };
        assert!(Access::default().check(&phone).await);
        let calls = ["find", "turn on", "find", "try 40003"];
        assert_eq!(phone.take_calls(), calls);
    }

    #[tokio::test(start_paused = true)]
    async fn without_a_connection_nothing_began() {
        let phone = Fake::default();
        let access = Access::default();
        assert!(!access.check(&phone).await);
        for request in [Request::ReadSaves, restore(), accept(), install()] {
            let failure = Failure::NotStarted(NO_CONNECTION.into());
            assert_eq!(access.ask(&phone, &request).await, Err(failure));
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_missing_permission_is_told_only_to_who_asked_for_something() {
        let phone = Fake {
            is_blind: true,
            ..Fake::default()
        };
        let access = Access::default();
        assert!(!access.check(&phone).await);
        let answer = access.ask(&phone, &Request::ReadSaves).await;
        assert_eq!(answer, Err(Failure::NotStarted("permission".into())));
    }

    #[tokio::test(start_paused = true)]
    async fn what_may_have_begun_is_never_asked_again() {
        let doubts = [
            Doubt::TimedOut,
            Doubt::TooLarge,
            Doubt::Unclear("cut".into()),
        ];
        for doubt in doubts {
            for request in [restore(), accept(), install()] {
                let phone = Fake {
                    failure: Some(RunError::Unsure(doubt.clone())),
                    ..Fake::at(40_001)
                };
                let answer = Access::default().ask(&phone, &request).await;
                let Err(Failure::Unsure(message)) = answer else {
                    panic!("{answer:?}");
                };
                assert!(!message.contains("Nada foi alterado"));
                let calls = phone.take_calls();
                let tries = calls.iter().filter(|call| call.starts_with("try"));
                assert_eq!(tries.count(), 1);
            }
        }
    }

    #[tokio::test(start_paused = true)]
    async fn a_phone_that_forgot_the_key_asks_for_a_pairing() {
        let phone = Fake {
            failure: Some(RunError::NotStarted(Obstacle::KeyRefused)),
            ..Fake::at(40_001)
        };
        let answer = Access::default().ask(&phone, &restore()).await;
        assert_eq!(answer, Err(Failure::NotStarted(FORGOTTEN.into())));
        assert!(!phone.take_calls().contains(&"turn on".into()));
    }

    #[tokio::test(start_paused = true)]
    async fn equal_readings_and_checks_at_once_run_once() {
        let (access, phone) = (Access::default(), Fake::at(40_001));
        let answers = tokio::join!(
            access.ask(&phone, &Request::ReadSaves),
            access.ask(&phone, &Request::ReadSaves),
        );
        assert_eq!(answers, (Ok("answer".into()), Ok("answer".into())));
        assert_eq!(phone.take_calls(), ["find", "try 40001"]);

        let checks = tokio::join!(access.check(&phone), access.check(&phone));
        assert_eq!(checks, (true, true));
        assert_eq!(phone.take_calls(), ["try 40001"]);
    }

    #[tokio::test(start_paused = true)]
    async fn a_reading_begun_before_a_write_ended_is_not_reused() {
        let (access, phone) = (Access::default(), Fake::at(40_001));
        access.check(&phone).await;
        for request in [restore(), accept()] {
            phone.take_calls();
            let write = access.ask(&phone, &request);
            let read_after = async |wait| {
                sleep(wait).await;
                access.ask(&phone, &Request::ReadSaves).await
            };
            let (_, early, late) =
                tokio::join!(write, read_after(WORK / 2), read_after(WORK + WORK / 4));
            assert!(early.is_ok() && late.is_ok());
            assert_eq!(phone.take_calls().len(), 3);
        }
    }

    #[tokio::test(start_paused = true)]
    async fn writes_wait_for_each_other() {
        let (access, phone) = (Access::default(), Fake::at(40_001));
        let (restore, accept, install, stage) = (restore(), accept(), install(), stage());
        let answers = tokio::join!(
            access.ask(&phone, &restore),
            access.ask(&phone, &accept),
            access.ask(&phone, &install),
            access.ask(&phone, &stage),
        );
        assert!(answers.0.is_ok() && answers.1.is_ok() && answers.2.is_ok() && answers.3.is_ok());
        assert!(!phone.ran_together.get());
    }

    #[tokio::test(start_paused = true)]
    async fn giving_up_on_a_reading_does_not_cancel_it_for_the_others() {
        let (access, phone) = (Access::default(), Fake::at(40_001));
        let hasty = timeout(WORK / 2, access.ask(&phone, &Request::Backups));
        let patient = access.ask(&phone, &Request::Backups);
        let (hasty, patient) = tokio::join!(hasty, patient);
        assert!(hasty.is_err());
        assert_eq!(patient, Ok("answer".into()));
    }

    #[tokio::test(start_paused = true)]
    async fn the_boxes_are_made_for_whatever_uses_them() {
        for (request, uses_boxes) in [
            (Request::ReadSaves, false),
            (Request::Backups, false),
            (restore(), false),
            (accept(), false),
            (Request::Catalog, true),
            (stage(), true),
            (install(), true),
        ] {
            let phone = Fake::at(40_001);
            Access::default().ask(&phone, &request).await.unwrap();
            assert_eq!(phone.take_calls()[0] == "boxes", uses_boxes);
        }
    }

    /// The person was told that the game did not close, and is playing again.
    #[tokio::test(start_paused = true)]
    async fn a_game_that_waited_too_long_is_not_closed() {
        let (access, phone) = (Access::default(), Fake::at(5));
        let close = Request::CloseGame {
            game: heimdall_types::Game::Terraria,
        };
        let begun = |phone: &Fake| {
            phone
                .take_calls()
                .iter()
                .any(|call| call.starts_with("try"))
        };
        let turn = access.writing.lock().await;
        let late = access.ask(&phone, &close).await;
        assert_eq!(late, Err(Failure::NotStarted(CLOSE_EXPIRED.into())));
        drop(turn);
        sleep(CLOSE_PATIENCE).await;
        assert!(!begun(&phone));

        phone.is_copying.set(true);
        let refused = access.ask(&phone, &close).await;
        assert_eq!(refused, Err(Failure::NotStarted(CLOSE_DURING_COPY.into())));
        assert!(!begun(&phone));

        phone.is_copying.set(false);
        assert!(access.ask(&phone, &close).await.is_ok());
        assert!(begun(&phone));
    }
}
