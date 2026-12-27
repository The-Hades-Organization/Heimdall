//! Calls to `NshBridge.kt` and its answers.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::sync::atomic::{AtomicI64, Ordering};

use serde::Serialize;
use tokio::sync::oneshot;

type Answer = Result<String, String>;

static WAITING: Mutex<BTreeMap<i64, oneshot::Sender<Answer>>> = Mutex::new(BTreeMap::new());
static NEXT: AtomicI64 = AtomicI64::new(1);

/// The answer is JSON. The error is ready for the person to read.
pub async fn call(command: &str, payload: &impl Serialize) -> Answer {
    let payload = serde_json::to_string(payload).map_err(|error| error.to_string())?;
    let id = NEXT.fetch_add(1, Ordering::Relaxed);
    let (sender, receiver) = oneshot::channel();
    waiting().insert(id, sender);
    if let Err(error) = platform::send(id, command, &payload) {
        waiting().remove(&id);
        return Err(format!("{command}: {error}"));
    }
    receiver
        .await
        .unwrap_or_else(|_| Err(format!("{command}: sem resposta")))
}

fn waiting() -> std::sync::MutexGuard<'static, BTreeMap<i64, oneshot::Sender<Answer>>> {
    WAITING
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
}

#[cfg(not(target_os = "android"))]
mod platform {
    pub fn send(_id: i64, _command: &str, _payload: &str) -> Result<(), String> {
        Err("só existe no Android".into())
    }
}

#[cfg(target_os = "android")]
mod platform {
    use jni::objects::{JClass, JObject, JString, JValue};
    use jni::sys::jlong;
    use jni::{JNIEnv, JavaVM};

    const CLASS: &str = "dev.hades.heimdall.bridge.NshBridge";

    pub fn send(id: i64, command: &str, payload: &str) -> Result<(), String> {
        let android = ndk_context::android_context();
        // SAFETY: Native Shell stored the VM of the process before any code of the app ran.
        let vm = unsafe { JavaVM::from_raw(android.vm().cast()) }.map_err(|e| e.to_string())?;
        let mut env = vm.attach_current_thread().map_err(|e| e.to_string())?;
        // SAFETY: a global reference that Native Shell never deletes.
        let context = unsafe { JObject::from_raw(android.context().cast()) };
        // The engine thread never returns to Java, which would free these references.
        let sent = env.with_local_frame(16, |env| call(env, &context, id, command, payload));
        sent.map_err(|error| {
            // With an exception pending, any other call would crash the app.
            env.exception_describe().ok();
            env.exception_clear().ok();
            error.to_string()
        })
    }

    fn call(
        env: &mut JNIEnv<'_>,
        context: &JObject<'_>,
        id: i64,
        command: &str,
        payload: &str,
    ) -> jni::errors::Result<()> {
        // A thread made by Rust only finds the classes of the system by name.
        let loader = env
            .call_method(context, "getClassLoader", "()Ljava/lang/ClassLoader;", &[])?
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
        let command = env.new_string(command)?;
        let payload = env.new_string(payload)?;
        env.call_static_method(
            JClass::from(class),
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
        if let Some(sender) = super::waiting().remove(&id) {
            // Whoever asked may have left the screen.
            sender.send(answer).ok();
        }
    }
}
