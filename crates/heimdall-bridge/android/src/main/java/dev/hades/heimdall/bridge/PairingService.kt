package dev.hades.heimdall.bridge

import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.util.Log
import androidx.annotation.MainThread
import androidx.core.app.RemoteInput
import androidx.core.app.ServiceCompat
import java.util.concurrent.CompletableFuture

internal class PairingCode(val port: Int, val code: String)

/** What the notification of the pairing says. */
internal enum class PairingStep { LOOKING, READY, PAIRING }

/**
 * Takes the pairing code in the reply of a notification, because Android closes
 * the window with the code when the person leaves it. It runs from the first
 * [ask] to [end]: only an app on the screen may start it, and by a second try
 * the person is already in the settings.
 */
class PairingService : Service() {
    private val mainHandler = Handler(Looper.getMainLooper())
    private val giveUp = Runnable { cancel() }
    private var search: AdbSearch? = null
    private var port: Int? = null

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        when (intent?.action) {
            REPLY -> reply(codeIn(intent))
            CANCEL -> cancel()
            else -> start()
        }
        return START_NOT_STICKY
    }

    private fun codeIn(intent: Intent): String {
        val text = RemoteInput.getResultsFromIntent(intent)?.getCharSequence(CODE) ?: return ""
        return text.filter { it in '0'..'9' }.toString()
    }

    private fun start() {
        isStarting = false
        try {
            // Even with nothing left to ask: Android crashes the app otherwise.
            ServiceCompat.startForeground(
                this,
                Notifications.PAIRING,
                Notifications.pairing(this, PairingStep.LOOKING, problem),
                ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE,
            )
        } catch (e: IllegalStateException) {
            Log.w(LOG_TAG, "Android refused the foreground service", e)
            pending?.completeExceptionally(ReadableFailure(NOT_STARTED, e))
            pending = null
        }
        if (pending == null) return stopNow()
        running = this
        look()
    }

    /** From scratch, because each window of the settings has a port of its own. */
    private fun look() {
        restartDeadline()
        search?.end()
        port = null
        show(PairingStep.LOOKING)
        search = AdbSearch(this, AdbSearch.PAIRING) {
            port = it
            // While a code is being tried, the window closes by itself.
            if (pending != null) showWindow()
        }.also { it.begin() }
    }

    private fun showWindow() = show(if (port == null) PairingStep.LOOKING else PairingStep.READY)

    private fun show(step: PairingStep) = Notifications.updatePairing(this, step, problem)

    private fun reply(code: String) {
        val request = pending
        if (request == null) {
            // Another code is being tried, or the notification outlived the process that asked.
            return if (running === this) show(PairingStep.PAIRING) else cancel()
        }
        val window = port
        // Android waits for the notification to change after each reply.
        if (window == null || code.length != CODE_LENGTH) {
            problem = if (window == null) WINDOW_CLOSED else WRONG_LENGTH
            return showWindow()
        }
        pending = null
        restartDeadline()
        show(PairingStep.PAIRING)
        request.complete(PairingCode(window, code))
    }

    private fun cancel() {
        // With a code being tried there is nobody to answer yet.
        if (running === this && pending == null) isCancelled = true
        stopNow()
        answerNothing()
    }

    private fun restartDeadline() {
        mainHandler.removeCallbacks(giveUp)
        mainHandler.postDelayed(giveUp, TIMEOUT_MS)
    }

    private fun stopNow() {
        release()
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
    }

    private fun release() {
        if (running === this) running = null
        mainHandler.removeCallbacks(giveUp)
        search?.end()
        search = null
    }

    /** Closing the app from the recent apps ends the process, and the pairing with it. */
    override fun onTaskRemoved(rootIntent: Intent?) {
        // The press of a shortcut has a task of its own, which is gone at once.
        if (rootIntent?.component?.className != ShortcutActivity::class.java.name) cancel()
    }

    /** No limit for this type up to Android 17, but others already got one. */
    override fun onTimeout(startId: Int, fgsType: Int) = cancel()

    override fun onDestroy() {
        val wasRunning = running === this
        release()
        if (wasRunning) answerNothing()
        super.onDestroy()
    }

    /** Only for the main thread. */
    internal companion object {
        const val REPLY = "dev.hades.heimdall.PAIRING_REPLY"
        const val CANCEL = "dev.hades.heimdall.PAIRING_CANCEL"
        const val CODE = "code"

        private const val CODE_LENGTH = 6

        /** For each code: long enough to find the window in the settings. */
        private const val TIMEOUT_MS = 5 * 60 * 1000L

        private const val WINDOW_CLOSED = "A janela com o código fechou."
        private const val WRONG_LENGTH = "O código tem 6 números."
        private const val NOT_STARTED =
            "O Android não deixou o pareamento começar. Volte ao Heimdall e tente de novo."

        private var running: PairingService? = null
        private var isStarting = false
        private var pending: CompletableFuture<PairingCode?>? = null
        private var problem: String? = null

        /** For the next [ask] of this same pairing. */
        private var isCancelled = false

        /** Null when the person gave up or took too long. */
        @MainThread
        fun ask(context: Context, why: String?): CompletableFuture<PairingCode?> {
            nsdManager(context) // Fails here, where the person gets to read why.
            answerNothing()
            if (isCancelled) {
                isCancelled = false
                return CompletableFuture.completedFuture(null)
            }
            val request = CompletableFuture<PairingCode?>()
            pending = request
            problem = why
            running?.let {
                it.look()
                return request
            }
            if (isStarting) return request
            try {
                context.startForegroundService(Intent(context, PairingService::class.java))
                isStarting = true
            } catch (e: IllegalStateException) {
                pending = null
                throw ReadableFailure(NOT_STARTED, e)
            }
            return request
        }

        /** While it starts there is no one to stop: [start] will see to it. */
        @MainThread
        fun end() {
            running?.stopNow()
            isCancelled = false
            answerNothing()
        }

        private fun answerNothing() {
            val request = pending
            pending = null
            request?.complete(null)
        }
    }
}
