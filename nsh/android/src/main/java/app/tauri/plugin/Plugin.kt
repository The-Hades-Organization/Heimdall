package app.tauri.plugin

import android.app.Activity
import android.content.Intent
import android.webkit.WebView
import androidx.activity.result.ActivityResult
import androidx.appcompat.app.AppCompatActivity
import app.tauri.annotation.TauriPlugin
import dev.hades.heimdall.bridge.AskActivity

/**
 * What `BridgePlugin` takes from the class of Tauri, so that the same commands serve both
 * interfaces. The activity of Native Shell takes no results, so [AskActivity] does.
 */
abstract class Plugin(private val activity: Activity) {
    open fun onWebViewHistoryChanged(webView: WebView) = Unit

    open fun onResume(activity: AppCompatActivity) = Unit

    open fun onStop(activity: AppCompatActivity) = Unit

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
