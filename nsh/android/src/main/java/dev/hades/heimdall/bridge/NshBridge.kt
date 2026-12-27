package dev.hades.heimdall.bridge

import android.content.Context
import android.util.Log
import androidx.core.content.ContextCompat
import org.json.JSONObject

/** What Rust calls in the app drawn by Native Shell, in place of `BridgePlugin`. */
object NshBridge {
    /** In Rust. Exactly one of the two texts is not null. */
    @JvmStatic
    external fun answer(id: Long, value: String?, error: String?)

    /** From any thread. The command runs on the main one, as with Tauri. */
    @JvmStatic
    fun call(context: Context, command: String, payload: String, id: Long) {
        ContextCompat.getMainExecutor(context).execute {
            try {
                answer(id, run(context, command, payload), null)
            } catch (e: Exception) {
                Log.e(LOG_TAG, "$command failed", e)
                answer(id, null, (e as? ReadableFailure)?.message ?: "Erro inesperado: $command")
            }
        }
    }

    private fun run(context: Context, command: String, payload: String): String {
        when (command) {
            "colors" -> return SystemColors.read(context).toString()
            "privilegedProgram" -> return JSONObject.quote(PrivilegedSide.program(context))
            "showGlance" -> Surfaces.show(context, Glance(JSONObject(payload)))
            "appVisible" -> {
                Surfaces.onAppVisible(context)
                return ShortcutActivity.takePress().toString()
            }
            "appLeft" -> Surfaces.onAppLeft(context)
            else -> throw IllegalArgumentException("unknown command: $command")
        }
        return "null"
    }
}
