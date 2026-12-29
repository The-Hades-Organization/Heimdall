package app.tauri.plugin

import android.app.Activity
import android.content.Intent
import androidx.activity.result.ActivityResult
import app.tauri.annotation.TauriPlugin
import dev.hades.heimdall.bridge.AskActivity

/**
 * What `BridgePlugin` used from the class of Tauri, the base of 1.x. The activity
 * of Native Shell takes no results, so [AskActivity] does.
 */
abstract class Plugin(private val activity: Activity) {
    fun requestPermissionForAlias(alias: String, invoke: Invoke, callback: String) =
        requestPermissionForAliases(arrayOf(alias), invoke, callback)

    /** The callback looks at what was granted by itself. */
    fun requestPermissionForAliases(aliases: Array<String>, invoke: Invoke, callback: String) {
        val declared = checkNotNull(javaClass.getAnnotation(TauriPlugin::class.java)).permissions
        val permissions = declared.filter { it.alias in aliases }.flatMap { it.strings.toList() }
        AskActivity.askPermissions(activity.applicationContext, permissions) {
            javaClass.getMethod(callback, Invoke::class.java).invoke(this, invoke)
        }
    }

    fun startActivityForResult(invoke: Invoke, intent: Intent, callback: String) {
        AskActivity.open(activity.applicationContext, intent) { result ->
            javaClass.getMethod(callback, Invoke::class.java, ActivityResult::class.java)
                .invoke(this, invoke, result)
        }
    }
}
