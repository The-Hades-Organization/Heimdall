//! The host of the engine: calls to Kotlin, and the answers that come later.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use heimdall_engine::{Event, Host};
use serde::Serialize;
use serde::de::DeserializeOwned;
use tokio::runtime::Handle;
use tokio::sync::{mpsc, oneshot};

const NO_ANSWER: &str =
    "O Heimdall não conseguiu falar com o Android. Feche o app, abra de novo e repita.";

/// JSON, or an error ready for the person to read.
type Answer = Result<String, String>;

/// The way to the Kotlin side.
pub trait Kotlin: Send + Sync + 'static {
    /// The root of the data of the app, where v1.x also keeps its own.
    fn private_folder(&self) -> PathBuf;

    fn package(&self) -> String;

    /// Only hands the call over: [`Waiting::answer`] gets the answer, with the same `id`.
    /// The error is for the log.
    fn send(&self, id: i64, command: &str, payload: &str) -> Result<(), String>;
}

/// The calls that Kotlin still has to answer.
#[derive(Default)]
pub struct Waiting(Mutex<Calls>);

#[derive(Default)]
struct Calls {
    last: i64,
    waiting: BTreeMap<i64, oneshot::Sender<Answer>>,
}

impl Waiting {
    fn calls(&self) -> MutexGuard<'_, Calls> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn add(&self) -> (i64, oneshot::Receiver<Answer>) {
        let (sender, receiver) = oneshot::channel();
        let mut calls = self.calls();
        calls.last += 1;
        let id = calls.last;
        calls.waiting.insert(id, sender);
        (id, receiver)
    }

    /// From any thread. An answer that nobody waits for any more changes nothing.
    pub fn answer(&self, id: i64, answer: Answer) {
        let sender = self.calls().waiting.remove(&id);
        if let Some(sender) = sender {
            sender.send(answer).ok();
        }
    }
}

pub struct Phone<K> {
    kotlin: K,
    waiting: Arc<Waiting>,
    runtime: Handle,
    events: mpsc::UnboundedSender<Event>,
}

impl<K: Kotlin> Phone<K> {
    /// `events` gets what the engine has to tell.
    pub fn new(
        kotlin: K,
        waiting: Arc<Waiting>,
        runtime: Handle,
        events: mpsc::UnboundedSender<Event>,
    ) -> Self {
        Self {
            kotlin,
            waiting,
            runtime,
            events,
        }
    }

    #[cfg(test)]
    pub fn kotlin(&self) -> &K {
        &self.kotlin
    }
}

impl<K: Kotlin> Host for Phone<K> {
    fn private_folder(&self) -> Result<PathBuf, String> {
        Ok(self.kotlin.private_folder())
    }

    fn package(&self) -> String {
        self.kotlin.package()
    }

    fn runtime(&self) -> Handle {
        self.runtime.clone()
    }

    async fn call<T: DeserializeOwned + Send>(
        &self,
        command: &str,
        payload: impl Serialize + Send,
    ) -> Result<T, String> {
        let unanswered = |error: &dyn std::fmt::Display| {
            heimdall_core::log(&format!("bridge: {command}: {error}"));
            NO_ANSWER.to_owned()
        };
        let payload = serde_json::to_string(&payload).map_err(|error| unanswered(&error))?;
        let (id, answer) = self.waiting.add();
        if let Err(error) = self.kotlin.send(id, command, &payload) {
            self.waiting.answer(id, Err(String::new()));
            return Err(unanswered(&error));
        }
        // Kotlin said why it failed, to the person.
        let json = answer.await.map_err(|error| unanswered(&error))??;
        serde_json::from_str(&json).map_err(|error| unanswered(&error))
    }

    fn tell(&self, event: Event) {
        // Without a session there is nobody to tell.
        self.events.send(event).ok();
    }
}
