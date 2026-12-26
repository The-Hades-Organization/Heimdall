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

impl<R: Runtime> Bridge<R> {
    /// Calls a `@Command` method of `BridgePlugin.kt`. The error is ready for
    /// the person to read.
    #[cfg(target_os = "android")]
    pub async fn call<T: DeserializeOwned>(
        &self,
        command: &str,
        payload: impl Serialize,
    ) -> Result<T, String> {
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
    ) -> Result<T, String> {
        Err(format!("{command}: só existe no Android"))
    }
}

/// Kotlin already sends messages meant for the person; the rest goes to the log.
#[cfg(target_os = "android")]
fn explain(command: &str, error: tauri::plugin::mobile::PluginInvokeError) -> String {
    use tauri::plugin::mobile::PluginInvokeError::InvokeRejected;

    if let InvokeRejected(rejection) = &error
        && let Some(message) = &rejection.message
    {
        return message.clone();
    }
    eprintln!("bridge: {command}: {error}");
    "O Heimdall não conseguiu falar com o Android. Feche o app, abra de novo e repita.".into()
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

/// Kotlin only compiles in CI; these tests catch a name changed on one side
/// before that.
#[cfg(test)]
mod tests {
    use heimdall_types::{Action, Game};

    const MANIFEST: &str = include_str!("../android/src/main/AndroidManifest.xml");
    const PLUGIN: &str =
        include_str!("../android/src/main/java/dev/hades/heimdall/bridge/BridgePlugin.kt");
    const GAMES: &str =
        include_str!("../android/src/main/java/dev/hades/heimdall/bridge/InstalledGames.kt");

    #[test]
    fn every_command_exists_in_the_plugin() {
        let actions = [
            Action::InstallShizuku,
            Action::OpenAboutPhone,
            Action::OpenDeveloperOptions,
            Action::OpenShizuku,
            Action::RequestShizukuPermission,
        ];
        let commands = actions.map(Action::command);
        for command in commands.iter().chain(&["status", "readSaves", "colors"]) {
            let signature = format!("@Command\n    fun {command}(invoke: Invoke)");
            assert!(PLUGIN.contains(&signature), "missing {command}");
        }
    }

    #[test]
    fn every_game_is_visible_and_queried() {
        for game in Game::ALL {
            let package = game.package();
            assert!(MANIFEST.contains(&format!("<package android:name=\"{package}\" />")));
            let name = serde_json::to_string(&game).unwrap();
            assert!(GAMES.contains(&format!("{name} to \"{package}\"")));
        }
    }
}
