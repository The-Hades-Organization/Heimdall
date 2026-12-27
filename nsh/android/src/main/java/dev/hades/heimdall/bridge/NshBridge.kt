package dev.hades.heimdall.bridge

import android.app.Activity
import android.content.Context
import android.util.Log
import androidx.core.content.ContextCompat
import app.tauri.annotation.Command
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import java.lang.reflect.InvocationTargetException
import java.lang.reflect.Method
import org.json.JSONObject

/**
 * Takes the calls of Rust to the commands of [BridgePlugin], the same that Tauri calls, and
 * tells Rust what happens to the screen.
 */
internal object NshBridge {
    // The same numbers are in `bridge.rs`.
    const val STOPPED = 0
    const val STARTED = 1
    const val PAUSED = 2
    const val RESUMED = 3

    private const val NO_SCREEN = "O Heimdall precisa estar aberto na tela. Abra o app e repita."
    private const val UNEXPLAINED =
        "O Heimdall encontrou um erro inesperado. Feche o app, abra de novo e repita."

    private val commands = commandsOf(BridgePlugin::class.java)
    private val driveCommands = commandsOf(DriveCommands::class.java)

    /** Lives as long as the process, as with Tauri. Only for the main thread. */
    private var plugin: BridgePlugin? = null

    /** Needs no screen, so it may come first. Only for the main thread. */
    private var drive: DriveCommands? = null

    /** Rust takes the events from here on. */
    @Volatile
    private var isListening = false
    private var last = STOPPED

    /** The interface that came to the screen last. There may be two for a moment. */
    private var shown: Activity? = null

    /** In Rust. Exactly one of the two texts is not null. */
    @JvmStatic
    external fun answer(id: Long, value: String?, error: String?)

    /** In Rust. Must return at once. */
    @JvmStatic
    external fun screen(state: Int)

    /** Called once by Rust, before any command. The answer has what never changes. */
    @JvmStatic
    fun start(context: Context): String {
        onMain(context) {
            isListening = true
            screen(last)
        }
        return JSONObject()
            .put("folder", context.applicationContext.dataDir.path)
            .put("package", context.packageName)
            .toString()
    }

    /** From any thread. The command runs on the main one, as with Tauri. */
    @JvmStatic
    fun call(context: Context, command: String, payload: String, id: Long) =
        onMain(context) {
            run(context, command, payload) { value, error -> answer(id, value, error) }
        }

    private fun commandsOf(owner: Class<*>): Map<String, Method> = owner.methods
        .filter { it.isAnnotationPresent(Command::class.java) }
        .associateBy { it.name }

    /** Only for the main thread. */
    fun driveOf(context: Context) =
        drive ?: DriveCommands(context.applicationContext).also { drive = it }

    private fun onMain(context: Context, run: () -> Unit) =
        ContextCompat.getMainExecutor(context).execute(run)

    private fun run(
        context: Context,
        command: String,
        payload: String,
        answer: (String?, String?) -> Unit,
    ) {
        val ofDrive = driveCommands[command]
        val owner = if (ofDrive == null) plugin else driveOf(context)
        if (owner == null) return answer(null, NO_SCREEN)
        try {
            val method = requireNotNull(ofDrive ?: commands[command]) { "unknown command: $command" }
            // `null` is a call without arguments.
            val args = if (payload == "null") JSObject() else JSObject(payload)
            method.invoke(owner, Invoke(args, answer))
        } catch (e: Exception) {
            Log.e(LOG_TAG, "$command failed", (e as? InvocationTargetException)?.cause ?: e)
            answer(null, UNEXPLAINED)
        }
    }

    fun onCreated(activity: Activity) {
        if (plugin == null) plugin = BridgePlugin(activity)
    }

    fun onStarted(activity: Activity) {
        shown = activity
        onScreen(STARTED)
    }

    fun onResumed(activity: Activity) {
        shown = activity
        plugin?.onShown(activity)
        onScreen(RESUMED)
    }

    fun onPaused(activity: Activity) {
        if (activity === shown) onScreen(PAUSED)
    }

    fun onStopped(activity: Activity) {
        plugin?.onHidden(activity)
        // Android may stop an old one after the next is already on the screen.
        if (activity !== shown) return
        // A new font size or theme recreates it at once: no one left.
        if (!activity.isChangingConfigurations) onScreen(STOPPED)
    }

    fun onDestroyed(activity: Activity) {
        if (activity === shown) shown = null
    }

    private fun onScreen(state: Int) {
        last = state
        if (isListening) screen(state)
    }
}
