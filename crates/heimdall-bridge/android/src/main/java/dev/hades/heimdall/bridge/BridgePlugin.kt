package dev.hades.heimdall.bridge

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.provider.Settings
import android.util.Log
import android.view.WindowManager
import android.webkit.WebView
import androidx.activity.OnBackPressedCallback
import androidx.activity.result.ActivityResult
import androidx.appcompat.app.AppCompatActivity
import androidx.core.content.ContextCompat
import androidx.lifecycle.Lifecycle
import app.tauri.annotation.ActivityCallback
import app.tauri.annotation.Command
import app.tauri.annotation.Permission
import app.tauri.annotation.PermissionCallback
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CompletionException
import java.util.function.Supplier
import org.json.JSONArray
import org.json.JSONObject

/** Hidden in the SDK; this is the value of `Settings.Global.ADB_WIFI_ENABLED`. */
private const val WIRELESS_DEBUGGING = "adb_wifi_enabled"

private const val CAMERA = "camera"
private const val LOCAL_NETWORK = "localNetwork"
private const val NOTIFICATIONS = "notifications"

/** The first version that asks the person before an app talks to other devices. */
private const val ANDROID_17 = 37

private const val CAMERA_DENIED =
    "Sem a câmera, o Heimdall não lê o código. Tente de novo e permita o acesso. " +
        "Se o pedido não aparecer, permita a câmera nas Configurações, em Apps, Heimdall, Permissões."
private const val CAMERA_FAILED =
    "A câmera não abriu. Feche outros apps que possam estar usando a câmera e tente de novo."
private const val NETWORK_DENIED =
    "Sem acesso a dispositivos próximos, o Heimdall não fala com o outro celular. " +
        "Tente de novo e permita o acesso. Se o pedido não aparecer, permita os dispositivos " +
        "próximos nas Configurações, em Apps, Heimdall, Permissões."

private const val TILE_BY_HAND =
    "Neste celular, o botão entra à mão: abra as Configurações rápidas, toque em editar e " +
        "arraste o Heimdall para os botões ativos."
private const val WIDGET_BY_HAND =
    "A tela inicial não aceitou o pedido. Toque e segure nela, abra a lista de widgets e " +
        "escolha o Heimdall."

private const val UNEXPLAINED_FAILURE =
    "O Heimdall encontrou um erro inesperado. Feche o app, abra de novo e repita."

/** Tauri calls the commands on the main thread. */
@TauriPlugin(
    permissions = [
        Permission(strings = [Manifest.permission.CAMERA], alias = CAMERA),
        Permission(strings = [Manifest.permission.ACCESS_LOCAL_NETWORK], alias = LOCAL_NETWORK),
        Permission(strings = [Manifest.permission.POST_NOTIFICATIONS], alias = NOTIFICATIONS),
    ],
)
class BridgePlugin(activity: Activity) : Plugin(activity) {
    private val context: Context = activity.applicationContext
    private val network = LocalNetwork(context)

    /** A new font size recreates the activity and its WebView, but not the plugin. */
    private var currentActivity: Activity = activity
    private var webView: WebView? = null
    private var backCallback: OnBackPressedCallback? = null
    private var screenStaysOn = false
    private var pendingScan: Invoke? = null

    init {
        // Opening the app may be over before Tauri creates this.
        val state = (activity as? AppCompatActivity)?.lifecycle?.currentState
        if (state?.isAtLeast(Lifecycle.State.STARTED) == true) Surfaces.onAppVisible(context)
    }

    override fun onWebViewHistoryChanged(webView: WebView) {
        this.webView = webView
        backCallback?.isEnabled = webView.canGoBack()
    }

    override fun onResume(activity: AppCompatActivity) {
        if (activity !== currentActivity) {
            currentActivity = activity
            handleBack(activity)
            applyScreenStaysOn()
        }
        Surfaces.onAppVisible(context)
        ShizukuAccess.onReturnToApp()
    }

    override fun onStop(activity: AppCompatActivity) {
        // The camera is still the app, and so is the activity about to be recreated.
        if (pendingScan == null && !activity.isChangingConfigurations) Surfaces.onAppLeft(context)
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
    fun catalog(invoke: Invoke) {
        respondJson(invoke, ShizukuAccess.catalog(context))
    }

    @Command
    fun stage(invoke: Invoke) = attempt(invoke) {
        val saveId = invoke.getArgs().getString("id")
        respondJson(invoke, ShizukuAccess.stage(context, saveId))
    }

    @Command
    fun install(invoke: Invoke) = attempt(invoke) {
        val args = invoke.getArgs()
        val saveId = args.getString("saveId")
        val parcelId = args.getString("id")
        val expected = args.getString("expected")
        respondJson(invoke, ShizukuAccess.install(context, saveId, parcelId, expected))
    }

    /** The connection writes to the inbox before the first [install]. */
    @Command
    fun createBoxes(invoke: Invoke) = attempt(invoke) {
        ShizukuAccess.createBoxes(context)
        invoke.resolve()
    }

    @Command
    fun scan(invoke: Invoke) = attempt(invoke) {
        if (isGranted(Manifest.permission.CAMERA)) {
            openCamera(invoke)
        } else {
            requestPermissionForAlias(CAMERA, invoke, "onCameraAnswer")
        }
    }

    @PermissionCallback
    fun onCameraAnswer(invoke: Invoke) = attempt(invoke) {
        if (!isGranted(Manifest.permission.CAMERA)) throw ReadableFailure(CAMERA_DENIED)
        openCamera(invoke)
    }

    /** Tauri only answers the latest one, so an earlier scan ends here. */
    private fun openCamera(invoke: Invoke) {
        pendingScan?.let { resolveScan(it, null) }
        pendingScan = null
        startActivityForResult(invoke, Intent(context, ScanActivity::class.java), "onScanned")
        pendingScan = invoke
    }

    @ActivityCallback
    fun onScanned(invoke: Invoke, result: ActivityResult) = attempt(invoke) {
        pendingScan = null
        when (result.resultCode) {
            Activity.RESULT_OK -> resolveScan(invoke, result.data?.getStringExtra(ScanActivity.TEXT))
            ScanActivity.RESULT_CAMERA_FAILED -> throw ReadableFailure(CAMERA_FAILED)
            else -> resolveScan(invoke, null)
        }
    }

    private fun resolveScan(invoke: Invoke, text: String?) {
        invoke.resolve(JSObject().put("text", text?.let(::withoutEmoji) ?: JSONObject.NULL))
    }

    @Command
    fun phone(invoke: Invoke) {
        val phone = CompletableFuture.supplyAsync(
            Supplier {
                JSObject()
                    .put("name", withoutEmoji(phoneName()))
                    .put("addresses", JSONArray(network.addresses()))
            },
            background,
        )
        respond(invoke, phone) { invoke.resolve(it) }
    }

    private fun phoneName(): String =
        Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)
            ?.takeUnless { it.isBlank() }
            ?: Build.MODEL

    /**
     * Resolves once the person allowed it, and fails without `ask`. Before Android 17
     * there is nothing to ask.
     */
    @Command
    fun allowLocalNetwork(invoke: Invoke) = attempt(invoke) {
        if (localNetworkAllowed()) {
            invoke.resolve()
        } else if (!invoke.getArgs().getBoolean("ask")) {
            throw ReadableFailure(NETWORK_DENIED)
        } else {
            requestPermissionForAlias(LOCAL_NETWORK, invoke, "onLocalNetworkAnswer")
        }
    }

    @PermissionCallback
    fun onLocalNetworkAnswer(invoke: Invoke) = attempt(invoke) {
        requireLocalNetwork()
        invoke.resolve()
    }

    @Command
    fun announce(invoke: Invoke) = attempt(invoke) {
        requireLocalNetwork()
        val args = invoke.getArgs()
        respond(invoke, network.announce(args.getString("id"), args.getInt("port"))) {
            invoke.resolve()
        }
    }

    @Command
    fun find(invoke: Invoke) = attempt(invoke) {
        requireLocalNetwork()
        respond(invoke, network.find(invoke.getArgs().getString("id"))) {
            invoke.resolve(JSObject().put("addresses", JSONArray(it)))
        }
    }

    @Command
    fun stopNetwork(invoke: Invoke) = attempt(invoke) {
        network.stop()
        invoke.resolve()
    }

    @Command
    fun keepScreenOn(invoke: Invoke) = attempt(invoke) {
        screenStaysOn = invoke.getArgs().getBoolean("on")
        applyScreenStaysOn()
        invoke.resolve()
    }

    private fun applyScreenStaysOn() {
        val flag = WindowManager.LayoutParams.FLAG_KEEP_SCREEN_ON
        val window = currentActivity.window
        if (screenStaysOn) window.addFlags(flag) else window.clearFlags(flag)
    }

    @Command
    fun showGlance(invoke: Invoke) = attempt(invoke) {
        Surfaces.show(context, Glance(invoke.getArgs().getJSONObject("glance")))
        invoke.resolve()
    }

    @Command
    fun showCopy(invoke: Invoke) = attempt(invoke) {
        Surfaces.showCopy(context, CopyGlance(invoke.getArgs().getJSONObject("copy")))
        invoke.resolve()
    }

    /** With `glance` null there is no result to tell. */
    @Command
    fun endCopy(invoke: Invoke) = attempt(invoke) {
        Surfaces.endCopy(context, invoke.getArgs().optJSONObject("glance")?.let(::Glance))
        invoke.resolve()
    }

    @Command
    fun shortcuts(invoke: Invoke) = attempt(invoke) {
        val shortcuts = JSObject()
            .put("tile", Memory(context).hasTile ?: JSONObject.NULL)
            .put("widget", SyncWidget.isPlaced(context))
        invoke.resolve(shortcuts)
    }

    @Command
    fun addTile(invoke: Invoke) = attempt(invoke) {
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            throw ReadableFailure(TILE_BY_HAND)
        }
        SyncTile.add(context) { isThere ->
            if (isThere == null) {
                invoke.reject(TILE_BY_HAND)
            } else {
                invoke.resolve(JSObject().put("added", isThere))
            }
        }
    }

    @Command
    fun addWidget(invoke: Invoke) = attempt(invoke) {
        if (!SyncWidget.add(context)) throw ReadableFailure(WIDGET_BY_HAND)
        invoke.resolve(JSObject().put("asked", true))
    }

    @Command
    fun takeShortcut(invoke: Invoke) = attempt(invoke) {
        invoke.resolve(JSObject().put("pressed", ShortcutActivity.takePress()))
    }

    /** Asks only once in the life of the app. Any answer will do. */
    @Command
    fun allowNotifications(invoke: Invoke) = attempt(invoke) {
        val memory = Memory(context)
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU ||
            isGranted(Manifest.permission.POST_NOTIFICATIONS) ||
            memory.askedNotifications
        ) {
            invoke.resolve()
        } else {
            memory.askedNotifications = true
            requestPermissionForAlias(NOTIFICATIONS, invoke, "onNotificationsAnswer")
        }
    }

    @PermissionCallback
    fun onNotificationsAnswer(invoke: Invoke) = attempt(invoke) {
        // The copy that is waiting to be seen can now show its progress.
        Surfaces.copy?.let { Notifications.updateCopy(context, it) }
        invoke.resolve()
    }

    private fun isGranted(permission: String): Boolean =
        ContextCompat.checkSelfPermission(context, permission) == PackageManager.PERMISSION_GRANTED

    private fun localNetworkAllowed(): Boolean =
        Build.VERSION.SDK_INT < ANDROID_17 || isGranted(Manifest.permission.ACCESS_LOCAL_NETWORK)

    private fun requireLocalNetwork() {
        if (!localNetworkAllowed()) throw ReadableFailure(NETWORK_DENIED)
    }

    /** Tauri crashes on the way to Rust when a text has a character beyond 16 bits. */
    private fun withoutEmoji(text: String): String = text.filterNot { it.isSurrogate() }.trim()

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
