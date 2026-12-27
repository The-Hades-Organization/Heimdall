//! From `NshBridge.kt` to the session of the process, and back.

use std::sync::Arc;

use heimdall_host::{Phone, Session, WithDrive};

pub type Live = Session<WithDrive<Phone<platform::Java>>>;

/// The one of this process, made the first time. The error is for the person to read.
pub fn live() -> Result<&'static Arc<Live>, &'static str> {
    platform::live().map_err(|error| {
        heimdall_core::log(&format!("bridge: {error}"));
        "O Heimdall não conseguiu começar. Tire o app da lista de recentes e abra de novo."
    })
}

#[cfg(not(target_os = "android"))]
mod platform {
    use std::path::PathBuf;
    use std::sync::Arc;

    use heimdall_host::Kotlin;

    use super::Live;

    pub enum Java {}

    impl Kotlin for Java {
        fn private_folder(&self) -> PathBuf {
            match *self {}
        }

        fn package(&self) -> String {
            match *self {}
        }

        fn send(&self, _id: i64, _command: &str, _payload: &str) -> Result<(), String> {
            match *self {}
        }
    }

    pub fn live() -> Result<&'static Arc<Live>, &'static str> {
        Err("only Android has it")
    }
}

#[cfg(target_os = "android")]
mod platform {
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::path::PathBuf;
    use std::sync::{Arc, LazyLock, Mutex, OnceLock, PoisonError};
    use std::time::Duration;

    use heimdall_engine::{Engine, until_stopped};
    use heimdall_host::{
        GoogleAccount, GoogleDrive, Kotlin, Phone, Session, Waiting, WithDrive,
        send_with_app_closed,
    };
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::sys::{jint, jlong, jstring};
    use jni::{JNIEnv, JavaVM};
    use serde::Deserialize;
    use tokio::runtime::Runtime;
    use tokio::sync::mpsc;

    use super::Live;

    /// Android gives the whole job ten minutes, and part of them is already gone.
    const SENDING_LIMIT: Duration = Duration::from_secs(8 * 60);
    const CLASS: &str = "dev.hades.heimdall.bridge.NshBridge";

    // The same numbers are in `NshBridge.kt`.
    #[allow(dead_code)] // What any other number also means.
    const STOPPED: jint = 0;
    const STARTED: jint = 1;
    const PAUSED: jint = 2;
    const RESUMED: jint = 3;

    static WAITING: LazyLock<Arc<Waiting>> = LazyLock::new(Arc::default);
    /// The states of the screen, until there is a session to take them.
    static SCREEN: LazyLock<Screen> = LazyLock::new(|| {
        let (sender, receiver) = mpsc::unbounded_channel();
        (sender, Mutex::new(Some(receiver)))
    });

    type Screen = (
        mpsc::UnboundedSender<jint>,
        Mutex<Option<mpsc::UnboundedReceiver<jint>>>,
    );

    /// What never changes while the app is installed.
    #[derive(Clone, Deserialize)]
    pub struct Java {
        folder: PathBuf,
        package: String,
    }

    impl Kotlin for Java {
        fn private_folder(&self) -> PathBuf {
            self.folder.clone()
        }

        fn package(&self) -> String {
            self.package.clone()
        }

        fn send(&self, id: i64, command: &str, payload: &str) -> Result<(), String> {
            with_bridge(|env, class, context| {
                let command = env.new_string(command)?;
                let payload = env.new_string(payload)?;
                env.call_static_method(
                    class,
                    "call",
                    "(Landroid/content/Context;Ljava/lang/String;Ljava/lang/String;J)V",
                    &[
                        JValue::Object(context),
                        JValue::Object(&command),
                        JValue::Object(&payload),
                        JValue::Long(id),
                    ],
                )?;
                Ok(())
            })
        }
    }

    /// Outlives every screen, as the runtime is never dropped.
    struct Process {
        _runtime: Runtime,
        live: Arc<Live>,
    }

    pub fn live() -> Result<&'static Arc<Live>, String> {
        static PROCESS: OnceLock<Process> = OnceLock::new();
        static BEGINNING: Mutex<()> = Mutex::new(());
        if let Some(process) = PROCESS.get() {
            return Ok(&process.live);
        }
        let _turn = BEGINNING.lock().unwrap_or_else(PoisonError::into_inner);
        if PROCESS.get().is_none() {
            // One that fails has left nothing behind, and opening the app again tries again.
            let process = begin()?;
            return Ok(&PROCESS.get_or_init(|| process).live);
        }
        Ok(&PROCESS.get().ok_or("the process is gone")?.live)
    }

    fn begin() -> Result<Process, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .build()
            .map_err(|error| error.to_string())?;
        let java: Java = serde_json::from_str(&start()?).map_err(|error| error.to_string())?;
        let (sender, mut events) = mpsc::unbounded_channel();
        let handle = runtime.handle().clone();
        let phone = |java, sender| Phone::new(java, WAITING.clone(), handle.clone(), sender);
        let account = GoogleAccount::new(phone(java.clone(), sender.clone()));
        let drive = GoogleDrive::new(account.clone());
        let engine = Engine::with_account(phone(java, sender), Some(drive));
        // Kotlin tells the real state right after `start`, and each change of it.
        engine.start(false);
        let live = Session::new(WithDrive::new(engine, account), handle.clone());
        runtime.spawn({
            let live = live.clone();
            async move {
                while let Some(event) = events.recv().await {
                    live.on_event(event);
                }
            }
        });
        let states = SCREEN
            .1
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take();
        if let Some(mut states) = states {
            let live = live.clone();
            runtime.spawn(async move {
                while let Some(state) = states.recv().await {
                    match state {
                        STARTED => live.set_shown(true),
                        // Kotlin starts by telling the last state only.
                        RESUMED => {
                            live.set_shown(true);
                            live.set_on_screen(true);
                        }
                        PAUSED => live.set_on_screen(false),
                        _ => {
                            live.set_on_screen(false);
                            live.set_shown(false);
                        }
                    }
                }
            });
        }
        Ok(Process {
            _runtime: runtime,
            live,
        })
    }

    fn start() -> Result<String, String> {
        with_bridge(|env, class, context| {
            let answer = env
                .call_static_method(
                    class,
                    "start",
                    "(Landroid/content/Context;)Ljava/lang/String;",
                    &[JValue::Object(context)],
                )?
                .l()?;
            Ok(env.get_string(&JString::from(answer))?.into())
        })
    }

    fn with_bridge<T>(
        work: impl FnOnce(&mut JNIEnv<'_>, &JClass<'_>, &JObject<'_>) -> jni::errors::Result<T>,
    ) -> Result<T, String> {
        let android = ndk_context::android_context();
        // SAFETY: Native Shell stored the VM of the process before any code of the app ran.
        let vm = unsafe { JavaVM::from_raw(android.vm().cast()) }.map_err(|e| e.to_string())?;
        let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
        // SAFETY: a global reference that Native Shell never deletes.
        let context = unsafe { JObject::from_raw(android.context().cast()) };
        // The engine thread never returns to Java, which would free these references.
        let done = env.with_local_frame(16, |env| {
            // A thread made by Rust only finds the classes of the system by name.
            let loader = env
                .call_method(&context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
                .l()?;
            let name = env.new_string(CLASS)?;
            let class = env
                .call_method(
                    &loader,
                    "loadClass",
                    "(Ljava/lang/String;)Ljava/lang/Class;",
                    &[JValue::Object(&name)],
                )?
                .l()?;
            work(env, &JClass::from(class), &context)
        });
        done.map_err(|error: jni::errors::Error| {
            // With an exception pending, any other call would crash the app.
            env.exception_describe().ok();
            env.exception_clear().ok();
            error.to_string()
        })
    }

    /// `NshBridge.answer`: exactly one of the two texts is not null.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_hades_heimdall_bridge_NshBridge_answer(
        mut env: JNIEnv<'_>,
        _class: JClass<'_>,
        id: jlong,
        value: JString<'_>,
        error: JString<'_>,
    ) {
        let mut read = |text: &JString<'_>| {
            (!text.is_null()).then(|| env.get_string(text).map(String::from).unwrap_or_default())
        };
        let answer = match read(&error) {
            Some(error) => Err(error),
            None => Ok(read(&value).unwrap_or_default()),
        };
        WAITING.answer(id, answer);
    }

    /// `DriveSender.send`: blocks until the work ends or `Native.stop` is called.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_hades_heimdall_bridge_DriveSender_send(
        mut env: JNIEnv<'_>,
        _this: JObject<'_>,
        run: jlong,
        errand: JString<'_>,
        answer: JString<'_>,
    ) -> jstring {
        let mut read = |text: &JString<'_>| env.get_string(text).map(String::from);
        let (Ok(errand), Ok(answer)) = (read(&errand), read(&answer)) else {
            return std::ptr::null_mut();
        };
        let work = || until_stopped(run, SENDING_LIMIT, send_with_app_closed(errand, answer));
        let told = catch_unwind(AssertUnwindSafe(work)).unwrap_or_else(|_| "panicked".into());
        env.new_string(told)
            .map_or(std::ptr::null_mut(), JString::into_raw)
    }

    /// `NshBridge.screen`, in the main thread.
    #[unsafe(no_mangle)]
    pub extern "system" fn Java_dev_hades_heimdall_bridge_NshBridge_screen(
        _env: JNIEnv<'_>,
        _class: JClass<'_>,
        state: jint,
    ) {
        // The receiver only goes away with the process.
        SCREEN.0.send(state).ok();
    }
}
