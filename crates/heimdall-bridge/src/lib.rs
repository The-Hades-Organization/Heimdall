//! Connects the Tauri app to the Android module in `android/`.

use serde::Serialize;
use serde::de::DeserializeOwned;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Manager, Runtime};

pub struct Bridge<R: Runtime> {
    #[cfg(target_os = "android")]
    plugin: tauri::plugin::PluginHandle<R>,
    #[cfg(not(target_os = "android"))]
    _runtime: std::marker::PhantomData<fn() -> R>,
}

/// Both messages are ready for the person to read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    /// Kotlin said why it failed.
    Refused(String),
    /// No answer that makes sense, so the command may even have worked.
    NoAnswer(String),
}

impl From<CallError> for String {
    fn from(error: CallError) -> Self {
        match error {
            CallError::Refused(message) | CallError::NoAnswer(message) => message,
        }
    }
}

impl<R: Runtime> Bridge<R> {
    /// Calls a `@Command` method of `BridgePlugin.kt`.
    #[cfg(target_os = "android")]
    pub async fn call<T: DeserializeOwned>(
        &self,
        command: &str,
        payload: impl Serialize,
    ) -> Result<T, CallError> {
        self.plugin
            .run_mobile_plugin_async(command, payload)
            .await
            .map_err(|error| explain(command, error))
    }

    #[cfg(not(target_os = "android"))]
    #[allow(clippy::unused_async)]
    pub async fn call<T: DeserializeOwned>(
        &self,
        command: &str,
        _payload: impl Serialize,
    ) -> Result<T, CallError> {
        Err(CallError::Refused(format!(
            "{command}: só existe no Android"
        )))
    }
}

/// Kotlin already sends messages meant for the person; the rest goes to the log.
#[cfg(target_os = "android")]
fn explain(command: &str, error: tauri::plugin::mobile::PluginInvokeError) -> CallError {
    use tauri::plugin::mobile::PluginInvokeError::InvokeRejected;

    if let InvokeRejected(rejection) = &error
        && let Some(message) = &rejection.message
    {
        return CallError::Refused(message.clone());
    }
    eprintln!("bridge: {command}: {error}");
    CallError::NoAnswer(
        "O Heimdall não conseguiu falar com o Android. Feche o app, abra de novo e repita.".into(),
    )
}

pub fn init<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("heimdall-bridge")
        .setup(|app, _api| {
            app.manage(Bridge::<R> {
                #[cfg(target_os = "android")]
                plugin: _api
                    .register_android_plugin("dev.hades.heimdall.bridge", "BridgePlugin")?,
                #[cfg(not(target_os = "android"))]
                _runtime: std::marker::PhantomData,
            });
            Ok(())
        })
        .build()
}
