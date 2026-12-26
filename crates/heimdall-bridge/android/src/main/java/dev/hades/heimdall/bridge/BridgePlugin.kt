package dev.hades.heimdall.bridge

import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.net.Uri
import android.provider.Settings
import android.util.Log
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.appcompat.app.AppCompatActivity
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CompletionException
import java.util.function.Supplier
import org.json.JSONObject

/** Hidden in the SDK; this is the value of `Settings.Global.ADB_WIFI_ENABLED`. */
private const val WIRELESS_DEBUGGING = "adb_wifi_enabled"

private const val UNEXPLAINED_FAILURE =
    "O Heimdall encontrou um erro inesperado. Feche o app, abra de novo e repita."

/** Tauri calls the commands on the main thread. */
@TauriPlugin
class BridgePlugin(activity: Activity) : Plugin(activity) {
    private val context: Context = activity.applicationContext

    /** A new font size recreates the activity and its WebView, but not the plugin. */
    private var currentActivity: Activity = activity
    private var webView: WebView? = null
    private var backCallback: OnBackPressedCallback? = null

    override fun onWebViewHistoryChanged(webView: WebView) {
        this.webView = webView
        backCallback?.isEnabled = webView.canGoBack()
    }

    override fun onResume(activity: AppCompatActivity) {
        if (activity !== currentActivity) {
            currentActivity = activity
            handleBack(activity)
        }
        ShizukuAccess.onReturnToApp()
    }

    /** Tauri handles back only in the first activity; in the next ones it would close the app. */
    private fun handleBack(activity: AppCompatActivity) {
        val callback = object : OnBackPressedCallback(false) {
            override fun handleOnBackPressed() {
                webView?.goBack()
            }
        }
        activity.onBackPressedDispatcher.addCallback(activity, callback)
        backCallback = callback
        webView = null
    }

    @Command
    fun status(invoke: Invoke) {
        val status = CompletableFuture.supplyAsync(Supplier { buildStatus() }, background)
        respond(invoke, status) { invoke.resolve(it) }
    }

    @Command
    fun readSaves(invoke: Invoke) {
        respondJson(invoke, ShizukuAccess.readSaves(context))
    }

    @Command
    fun backups(invoke: Invoke) {
        respondJson(invoke, ShizukuAccess.backups(context))
    }

    @Command
    fun restore(invoke: Invoke) = attempt(invoke) {
        val backupId = invoke.getArgs().getString("id")
        respondJson(invoke, ShizukuAccess.restore(context, backupId))
    }

    @Command
    fun colors(invoke: Invoke) = attempt(invoke) {
        // The Activity follows a wallpaper change before the Application does.
        invoke.resolve(SystemColors.read(currentActivity))
    }

    @Command
    fun installShizuku(invoke: Invoke) = attempt(invoke) {
        val page = "details?id=${ShizukuAccess.PACKAGE}"
        openFirst(
            "Não foi possível abrir a loja. Procure por Shizuku na Play Store.",
            Intent(Intent.ACTION_VIEW, Uri.parse("market://$page")),
            Intent(Intent.ACTION_VIEW, Uri.parse("https://play.google.com/store/apps/$page")),
        )
        invoke.resolve()
    }

    @Command
    fun openAboutPhone(invoke: Invoke) = attempt(invoke) {
        openFirst(
            "Não foi possível abrir as Configurações. Abra-as e procure por Sobre o telefone.",
            Intent(Settings.ACTION_DEVICE_INFO_SETTINGS),
            Intent(Settings.ACTION_SETTINGS),
        )
        invoke.resolve()
    }

    @Command
    fun openDeveloperOptions(invoke: Invoke) = attempt(invoke) {
        openFirst(
            "Não foi possível abrir as Configurações. " +
                "Abra-as e procure por Opções do desenvolvedor.",
            Intent(Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS),
            Intent(Settings.ACTION_SETTINGS),
        )
        invoke.resolve()
    }

    @Command
    fun openShizuku(invoke: Invoke) = attempt(invoke) {
        val launch = context.packageManager.getLaunchIntentForPackage(ShizukuAccess.PACKAGE)
            ?: throw ReadableFailure(
                "Não foi possível abrir o Shizuku. Confira se ele está instalado e ativado.",
            )
        openFirst("Não foi possível abrir o Shizuku. Abra-o pela lista de aplicativos.", launch)
        invoke.resolve()
    }

    @Command
    fun requestShizukuPermission(invoke: Invoke) = attempt(invoke) {
        respond(invoke, ShizukuAccess.requestPermission(context)) { invoke.resolve() }
    }

    private fun buildStatus(): JSObject =
        JSObject()
            .put("shizuku", ShizukuAccess.status(context))
            .put("developerOptions", developerOptions())
            .put("wirelessDebugging", wirelessDebugging() ?: JSONObject.NULL)
            .put("games", InstalledGames.list(context))

    private fun developerOptions(): Boolean =
        Settings.Global.getInt(
            context.contentResolver,
            Settings.Global.DEVELOPMENT_SETTINGS_ENABLED,
            0,
        ) == 1

    /** Null when Android does not let us read it or never stored a value. */
    private fun wirelessDebugging(): Boolean? {
        return try {
            Settings.Global.getInt(context.contentResolver, WIRELESS_DEBUGGING) == 1
        } catch (_: Settings.SettingNotFoundException) {
            null
        } catch (e: SecurityException) {
            Log.i(LOG_TAG, "Android does not let us read Wireless debugging", e)
            null
        }
    }

    /** Tries each screen in order and stays on the first one that opens. */
    private fun openFirst(failure: String, vararg screens: Intent) {
        for (screen in screens) {
            try {
                currentActivity.startActivity(screen)
                return
            } catch (e: ActivityNotFoundException) {
                Log.w(LOG_TAG, "No app for ${screen.action}", e)
            } catch (e: SecurityException) {
                Log.w(LOG_TAG, "Refused to open ${screen.action}", e)
            }
        }
        throw ReadableFailure(failure)
    }

    private fun attempt(invoke: Invoke, command: () -> Unit) {
        try {
            command()
        } catch (e: Exception) {
            invoke.reject(message(e))
        }
    }

    /** Passes the text from the privileged process along unopened. */
    private fun respondJson(invoke: Invoke, reply: CompletableFuture<String>) {
        respond(invoke, reply) { invoke.resolve(JSObject().put("json", it)) }
    }

    private fun <T> respond(
        invoke: Invoke,
        result: CompletableFuture<T>,
        resolve: (T) -> Unit,
    ) {
        result.whenComplete { value, error ->
            if (error == null) resolve(value) else invoke.reject(message(error))
        }
    }

    private fun message(error: Throwable): String {
        val source = (error as? CompletionException)?.cause ?: error
        (source as? ReadableFailure)?.message?.let { return it }
        Log.e(LOG_TAG, "Unexpected failure", source)
        return UNEXPLAINED_FAILURE
    }
}
