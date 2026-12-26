//! Liga o app Tauri ao módulo Android em `android/`.

use serde::Serialize;
use serde::de::DeserializeOwned;
use tauri::plugin::{Builder, TauriPlugin};
use tauri::{Manager, Runtime};

pub struct Ponte<R: Runtime> {
    #[cfg(target_os = "android")]
    plugin: tauri::plugin::PluginHandle<R>,
    #[cfg(not(target_os = "android"))]
    _runtime: std::marker::PhantomData<fn() -> R>,
}

impl<R: Runtime> Ponte<R> {
    /// Chama um método `@Command` do `PontePlugin.kt`.
    #[cfg(target_os = "android")]
    pub async fn chamar<T: DeserializeOwned>(
        &self,
        comando: &str,
        dados: impl Serialize,
    ) -> Result<T, String> {
        self.plugin
            .run_mobile_plugin_async(comando, dados)
            .await
            .map_err(|e| e.to_string())
    }

    #[cfg(not(target_os = "android"))]
    #[allow(clippy::unused_async)]
    pub async fn chamar<T: DeserializeOwned>(
        &self,
        comando: &str,
        _dados: impl Serialize,
    ) -> Result<T, String> {
        Err(format!("{comando}: só existe no Android"))
    }
}

pub fn iniciar<R: Runtime>() -> TauriPlugin<R> {
    Builder::new("heimdall-ponte")
        .setup(|app, _api| {
            app.manage(Ponte::<R> {
                #[cfg(target_os = "android")]
                plugin: _api.register_android_plugin("dev.hades.heimdall.ponte", "PontePlugin")?,
                #[cfg(not(target_os = "android"))]
                _runtime: std::marker::PhantomData,
            });
            Ok(())
        })
        .build()
}
