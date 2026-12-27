package dev.hades.heimdall.bridge

import android.Manifest
import android.app.Activity
import android.content.ActivityNotFoundException
import android.content.Context
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.os.Build
import android.os.Handler
import android.os.Looper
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

private const val CAMERA = "camera"
private const val LOCAL_NETWORK = "localNetwork"
private const val NOTIFICATIONS = "notifications"

private const val CAMERA_DENIED =
    "Sem a câmera, o Heimdall não lê o código. Tente de novo e permita o acesso. " +
        "Se o pedido não aparecer, permita a câmera nas Configurações, em Apps, Heimdall, Permissões."
private const val CAMERA_FAILED =
    "A câmera não abriu. Feche outros apps que possam estar usando a câmera e tente de novo."
private const val NETWORK_DENIED =
    "Sem acesso a dispositivos próximos, o Heimdall não fala com o outro celular. " +
        "Tente de novo e permita o acesso. Se o pedido não aparecer, permita os dispositivos " +
        "próximos nas Configurações, em Apps, Heimdall, Permissões."

private const val NOTIFICATIONS_OFF =
    "O código do pareamento é digitado em uma notificação do Heimdall, e elas estão desligadas. " +
        "Permita as notificações nas Configurações, em Apps, Heimdall, Notificações, e tente de novo."

private const val TILE_BY_HAND =
    "Neste celular, o botão entra à mão: abra as Configurações rápidas, toque em editar e " +
        "arraste o Heimdall para os botões ativos."
private const val WIDGET_BY_HAND =
    "A tela inicial não aceitou o pedido. Toque e segure nela, abra a lista de widgets e " +
        "escolha o Heimdall."

/** Far longer than between the camera and the app, in either direction. */
private const val CAMERA_CHANGE_MS = 5_000L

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
    private val mainHandler = Handler(Looper.getMainLooper())

    /** A new font size recreates the activity and its WebView, but not the plugin. */
    private var currentActivity: Activity = activity
    private var webView: WebView? = null
    private var backCallback: OnBackPressedCallback? = null
    private var screenStaysOn = false
    private var pendingScan: Invoke? = null

    /** The interface stopped, and it was not only to be recreated. */
    private var isHidden = false

    init {
        // Opening the app may be over before Tauri creates this.
        val state = (activity as? AppCompatActivity)?.lifecycle?.currentState
        if (state?.isAtLeast(Lifecycle.State.STARTED) == true) Surfaces.onAppVisible(context)
        AheadJob.keepScheduled(context)
    }

    override fun onWebViewHistoryChanged(webView: WebView) {
        this.webView = webView
        backCallback?.isEnabled = webView.canGoBack()
    }

    override fun onResume(activity: AppCompatActivity) {
        if (activity !== currentActivity) handleBack(activity)
        onShown(activity)
    }

    override fun onStop(activity: AppCompatActivity) = onHidden(activity)

    internal fun onShown(activity: Activity) {
        if (activity !== currentActivity) {
            currentActivity = activity
            applyScreenStaysOn()
        }
        isHidden = false
        Surfaces.onAppVisible(context)
        giveUpLostScan()
    }

    /** With the app on the screen there is no camera: it ended without an answer. */
    private fun giveUpLostScan() {
        val scan = pendingScan ?: return
        val giveUp = {
            if (scan === pendingScan && !isHidden) {
                pendingScan = null
                resolveScan(scan, null)
            }
        }
        mainHandler.postDelayed(giveUp, CAMERA_CHANGE_MS)
    }

    internal fun onHidden(activity: Activity) {
        // An older one may stop after the next is already on the screen.
        if (activity !== currentActivity || activity.isChangingConfigurations) return
        isHidden = true
        // The camera is still the app.
        if (pendingScan == null) Surfaces.onAppLeft(context)
    }

    /** The app comes back right after the camera, unless it was closed with it. */
    private fun endScan() {
        pendingScan = null
        mainHandler.postDelayed(
            { if (isHidden && pendingScan == null) Surfaces.onAppLeft(context) },
            CAMERA_CHANGE_MS,
        )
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

    /** Path of the program that ADB runs. */
    @Command
    fun privilegedProgram(invoke: Invoke) = attempt(invoke) {
        invoke.resolve(JSObject().put("path", PrivilegedSide.program(context)))
    }

    /** `port` is null when Wireless debugging is off or does not show up in time. */
    @Command
    fun findAdb(invoke: Invoke) = attempt(invoke) {
        requireLocalNetwork()
        val port = if (WirelessDebugging.isOn(context) == false) {
            CompletableFuture.completedFuture<Int?>(null)
        } else {
            AdbSearch.findPort(context)
        }
        respond(invoke, port) { invoke.resolve(JSObject().put("port", it ?: JSONObject.NULL)) }
    }

    @Command
    fun turnOnWirelessDebugging(invoke: Invoke) {
        val isOn = CompletableFuture.supplyAsync(
            Supplier { WirelessDebugging.turnOn(context, network.wifi()) },
            background,
        )
        respond(invoke, isOn) { invoke.resolve(JSObject().put("on", it)) }
    }

    /**
     * Call it with the app on the screen; later tries may come from outside. With
     * both fields null, the person gave up or took too long.
     */
    @Command
    fun awaitPairingCode(invoke: Invoke) = attempt(invoke) {
        val missing = ArrayList<String>()
        if (!localNetworkAllowed()) missing.add(LOCAL_NETWORK)
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU &&
            !isGranted(Manifest.permission.POST_NOTIFICATIONS)
        ) {
            missing.add(NOTIFICATIONS)
            Memory(context).askedNotifications = true
        }
        if (missing.isEmpty()) {
            askPairingCode(invoke)
        } else {
            requestPermissionForAliases(missing.toTypedArray(), invoke, "onPairingAnswer")
        }
    }

    @PermissionCallback
    fun onPairingAnswer(invoke: Invoke) = attempt(invoke) { askPairingCode(invoke) }

    private fun askPairingCode(invoke: Invoke) {
        requireLocalNetwork()
        if (!Notifications.canPair(context)) throw ReadableFailure(NOTIFICATIONS_OFF)
        val answer = PairingService.ask(context, invoke.getArgs().textOrNull("problem"))
        respond(invoke, answer) {
            val code = JSObject()
                .put("port", it?.port ?: JSONObject.NULL)
                .put("code", it?.code ?: JSONObject.NULL)
            invoke.resolve(code)
        }
    }

    @Command
    fun endPairing(invoke: Invoke) = attempt(invoke) {
        PairingService.end()
        val isPaired = invoke.getArgs().getBoolean("paired")
        if (isPaired && !Surfaces.isAppVisible) Notifications.showPaired(context)
        invoke.resolve()
    }

    /** The connection writes to the inbox before the program does. */
    @Command
    fun createBoxes(invoke: Invoke) = attempt(invoke) {
        PrivilegedSide.createBoxes(context)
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
        // Another took its place, or it was given up: it has its answer.
        if (invoke !== pendingScan) return@attempt
        endScan()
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
                    .put("name", withoutEmoji(phoneName(context)))
                    .put("addresses", JSONArray(network.addresses()))
            },
            background,
        )
        respond(invoke, phone) { invoke.resolve(it) }
    }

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
        val args = invoke.getArgs()
        val reached = args.getJSONArray("reached")
        Surfaces.showCopy(
            context,
            CopyGlance(args.getJSONObject("copy")),
            Glance(args.getJSONObject("shown")),
            args.optJSONObject("kept")?.let(::Glance),
            List(reached.length()) { reached.getString(it) }.toSet(),
        )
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
        val added = Widgets.added(context)
        val shortcuts = JSObject()
            .put("tile", Memory(context).hasTile ?: JSONObject.NULL)
            .put("widget", added.isNotEmpty())
            .put("added", JSONArray(added.map { it.id }))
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
        val id = invoke.getArgs().getString("kind")
        val kind = WidgetKind.entries.first { it.id == id }
        if (!Widgets.add(context, kind)) throw ReadableFailure(WIDGET_BY_HAND)
        invoke.resolve(JSObject().put("asked", true))
    }

    @Command
    fun worksAhead(invoke: Invoke) = attempt(invoke) {
        val memory = Memory(context)
        if (memory.refusedAhead && WirelessDebugging.isOn(context) == true) {
            memory.refusedAhead = false
        }
        invoke.resolve(
            JSObject()
                .put("on", memory.worksAhead)
                .put("sends", memory.sendsAhead)
                .put("refused", memory.refusedAhead),
        )
    }

    @Command
    fun setWorksAhead(invoke: Invoke) = attempt(invoke) {
        val memory = Memory(context)
        memory.worksAhead = invoke.getArgs().getBoolean("on")
        memory.sendsAhead = invoke.getArgs().getBoolean("sends")
        memory.refusedAhead = false
        AheadJob.keepScheduled(context)
        invoke.resolve()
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

    private fun localNetworkAllowed(): Boolean = localNetworkAllowed(context)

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
    fun openAboutPhone(invoke: Invoke) = attempt(invoke) {
        openFirst(
            "Não foi possível abrir as Configurações. Abra-as e procure por Sobre o telefone.",
            Intent(Settings.ACTION_DEVICE_INFO_SETTINGS),
            Intent(Settings.ACTION_SETTINGS),
        )
        invoke.resolve()
    }

    @Command
    fun openWirelessDebugging(invoke: Invoke) = attempt(invoke) {
        openFirst(
            "Não foi possível abrir as Configurações. Abra-as e procure por Depuração por Wi-Fi.",
            WirelessDebugging.screen(),
            WirelessDebugging.developerScreen(),
            Intent(Settings.ACTION_SETTINGS),
        )
        invoke.resolve()
    }

    /** Has the button that force stops the game. */
    @Command
    fun openGameInfo(invoke: Invoke) = attempt(invoke) {
        val packageName = InstalledGames.packageOf(invoke.getArgs().getString("game"))
        openFirst(
            "Não foi possível abrir as informações do jogo. Abra as Configurações e procure por Apps.",
            Intent(
                Settings.ACTION_APPLICATION_DETAILS_SETTINGS,
                Uri.fromParts("package", packageName, null),
            ),
        )
        invoke.resolve()
    }

    private fun buildStatus(): JSObject =
        JSObject()
            .put("developerOptions", WirelessDebugging.developerOptions(context))
            .put("wirelessDebugging", WirelessDebugging.isOn(context) ?: JSONObject.NULL)
            .put("onWifi", network.wifi() != null)
            .put("games", InstalledGames.list(context))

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
