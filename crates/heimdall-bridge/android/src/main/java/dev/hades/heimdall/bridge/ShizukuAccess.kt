package dev.hades.heimdall.bridge

import android.content.ComponentName
import android.content.Context
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.RemoteException
import android.util.Log
import androidx.annotation.MainThread
import app.tauri.plugin.JSObject
import java.util.UUID
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.ExecutionException
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import java.util.concurrent.atomic.AtomicBoolean
import java.util.function.Supplier
import rikka.shizuku.Shizuku

internal const val LOG_TAG = "Heimdall"

/** Message ready for the person to read. */
internal class ReadableFailure(message: String, cause: Throwable? = null) :
    Exception(message, cause)

/** Threads for work that must stay off the main one. Lives as long as the process. */
internal val background: ExecutorService = Executors.newCachedThreadPool()

/** Takes the Rust core to a process with the shell uid. */
internal object ShizukuAccess {
    const val PACKAGE = "moe.shizuku.privileged.api"

    private const val STARTUP_WAIT_MS = 1_000L
    private const val BINDER_TIMEOUT_MS = 8_000L
    private const val SERVICE_TIMEOUT_MS = 15_000L
    private const val READ_TIMEOUT_MS = 60_000L
    private const val ANSWER_TIMEOUT_MS = 120_000L
    private const val RETURN_GRACE_MS = 1_000L

    private const val NOT_INSTALLED =
        "O Shizuku não está instalado. Instale o Shizuku e tente de novo."
    private const val NOT_RUNNING =
        "O Shizuku não está em execução. Abra o Shizuku, inicie-o e tente de novo."
    private const val STOPPED =
        "O Shizuku parou no meio do caminho. Abra o Shizuku, inicie-o e tente de novo."
    private const val TOO_OLD =
        "Esta versão do Shizuku é antiga demais. Atualize o Shizuku e tente de novo."
    private const val NOT_GRANTED =
        "O Heimdall ainda não tem permissão no Shizuku. Permita o acesso e tente de novo."
    private const val DENIED =
        "O acesso foi negado no Shizuku. Abra o Shizuku e libere o Heimdall em aplicativos autorizados."
    private const val NO_ANSWER =
        "O pedido de permissão ficou sem resposta. Peça de novo e escolha uma opção."
    private const val SERVICE_DID_NOT_START =
        "O Shizuku não respondeu a tempo. Reinicie o Shizuku e tente de novo."
    private const val READ_TOOK_TOO_LONG =
        "A leitura dos saves demorou demais e foi interrompida. Tente de novo."
    private const val ACCESS_FAILED =
        "O acesso aos saves falhou. Tente de novo; se continuar, reinicie o Shizuku."

    private val mainHandler = Handler(Looper.getMainLooper())
    private val alreadyWaited = AtomicBoolean(false)

    /** Guarded by `this`. */
    private var currentRead: CompletableFuture<String>? = null

    /** The two below only change on the main thread. */
    private var currentRequest: PermissionRequest? = null
    private var lastCode = 0

    /** May block for up to a second; do not call on the main thread. */
    fun status(context: Context): JSObject {
        val installed = isInstalled(context)
        var running = false
        var granted = false
        var denied = false
        if (installed) {
            // The binder arrives shortly after the process starts. Without this
            // wait, the first screen would say Shizuku is stopped.
            if (alreadyWaited.compareAndSet(false, true)) waitForBinder(STARTUP_WAIT_MS)
            try {
                running = Shizuku.pingBinder()
                if (running && !Shizuku.isPreV11()) {
                    granted = isGranted()
                    denied = !granted && isPermanentlyDenied()
                }
            } catch (e: RuntimeException) {
                Log.w(LOG_TAG, "Shizuku stopped during the status check", e)
                running = false
                granted = false
            }
        }
        return JSObject()
            .put("installed", installed)
            .put("running", running)
            .put("granted", granted)
            .put("denied", denied)
    }

    /**
     * Shows the Shizuku prompt and completes when the person answers, whatever
     * the answer. Throws [ReadableFailure] when asking is not even possible.
     */
    @MainThread
    fun requestPermission(context: Context): CompletableFuture<Unit> {
        currentRequest?.let { return it.answer }
        if (!isInstalled(context)) throw ReadableFailure(NOT_INSTALLED)
        if (!Shizuku.pingBinder()) throw ReadableFailure(NOT_RUNNING)
        if (Shizuku.isPreV11()) throw ReadableFailure(TOO_OLD)
        try {
            if (isGranted()) return CompletableFuture.completedFuture(Unit)
            if (isPermanentlyDenied()) throw ReadableFailure(DENIED)
        } catch (e: RuntimeException) {
            throw translate(e)
        }

        val request = PermissionRequest(++lastCode)
        currentRequest = request
        request.answer.whenComplete { _, _ ->
            request.release()
            currentRequest = null
        }
        request.send()
        return request.answer
    }

    /**
     * The Shizuku dialog covers the app. If the person is back and no answer
     * came, they left without answering.
     */
    @MainThread
    fun onReturnToApp() {
        currentRequest?.waitAtMost(RETURN_GRACE_MS)
    }

    /**
     * One read at a time: a call made during a read gets that read's result.
     * Errors arrive as [ReadableFailure].
     */
    @Synchronized
    fun readSaves(context: Context): CompletableFuture<String> {
        currentRead?.let { return it }
        val pending = CompletableFuture.supplyAsync(
            Supplier {
                try {
                    read(context)
                } catch (e: Exception) {
                    throw translate(e)
                }
            },
            background,
        )
        currentRead = pending
        pending.whenComplete { _, _ -> synchronized(this) { currentRead = null } }
        return pending
    }

    private fun read(context: Context): String {
        if (!isInstalled(context)) throw ReadableFailure(NOT_INSTALLED)
        if (!waitForBinder(BINDER_TIMEOUT_MS)) throw ReadableFailure(NOT_RUNNING)
        if (Shizuku.isPreV11()) throw ReadableFailure(TOO_OLD)
        if (!isGranted()) throw ReadableFailure(if (isPermanentlyDenied()) DENIED else NOT_GRANTED)

        val args = serviceArgs(context)
        val connection = Connection()
        val onStopped = Shizuku.OnBinderDeadListener { connection.fail() }
        Shizuku.addBinderDeadListener(onStopped, mainHandler)
        try {
            Shizuku.bindUserService(args, connection)
            val service = await(connection.service, SERVICE_TIMEOUT_MS, SERVICE_DID_NOT_START)
            // A Binder call has no timeout of its own. If this one expires, the
            // unbind ends the process and frees the thread.
            val answer = CompletableFuture.supplyAsync(
                Supplier { service.readSaves() },
                background,
            )
            return await(answer, READ_TIMEOUT_MS, READ_TOOK_TOO_LONG)
        } finally {
            Shizuku.removeBinderDeadListener(onStopped)
            release(args, connection)
        }
    }

    private fun serviceArgs(context: Context): Shizuku.UserServiceArgs =
        Shizuku.UserServiceArgs(
            ComponentName(context.packageName, PrivilegedService::class.java.name),
        )
            .daemon(false)
            // The API keeps one connection per tag until the old process dies. With
            // a fixed tag, back-to-back reads would inherit that disconnect.
            .tag("heimdall-saves-${UUID.randomUUID()}")
            .processNameSuffix("saves")
            .version(installedVersion(context))

    private fun release(args: Shizuku.UserServiceArgs, connection: Connection) {
        try {
            Shizuku.unbindUserService(args, connection, true)
        } catch (e: RuntimeException) {
            // Without Shizuku, the privileged process is already gone.
            Log.w(LOG_TAG, "Shizuku did not answer the unbind", e)
        }
    }

    private fun <T> await(future: CompletableFuture<T>, timeoutMs: Long, tooLong: String): T =
        try {
            future.get(timeoutMs, TimeUnit.MILLISECONDS)
        } catch (e: TimeoutException) {
            throw ReadableFailure(tooLong, e)
        } catch (e: ExecutionException) {
            throw e.cause ?: e
        }

    /** When the app starts cold, Shizuku only delivers the binder after the process is up. */
    private fun waitForBinder(timeoutMs: Long): Boolean {
        val arrived = CountDownLatch(1)
        val listener = Shizuku.OnBinderReceivedListener { arrived.countDown() }
        Shizuku.addBinderReceivedListenerSticky(listener, mainHandler)
        try {
            return arrived.await(timeoutMs, TimeUnit.MILLISECONDS) && Shizuku.pingBinder()
        } finally {
            Shizuku.removeBinderReceivedListener(listener)
        }
    }

    private fun translate(error: Exception): ReadableFailure {
        if (error is ReadableFailure) return error
        Log.e(LOG_TAG, "Shizuku access failed", error)
        // The Shizuku API wraps RemoteException in RuntimeException.
        val stopped = error is RemoteException || error.cause is RemoteException
        return when {
            stopped || !Shizuku.pingBinder() -> ReadableFailure(STOPPED, error)
            error is SecurityException -> ReadableFailure(NOT_GRANTED, error)
            else -> ReadableFailure(ACCESS_FAILED, error)
        }
    }

    private fun isInstalled(context: Context): Boolean =
        try {
            context.packageManager.getPackageInfo(PACKAGE, 0)
            true
        } catch (_: PackageManager.NameNotFoundException) {
            false
        }

    private fun isGranted(): Boolean =
        Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED

    /**
     * Unlike Android, Shizuku only returns `true` here when the refusal was
     * stored and a new request would be denied without showing anything.
     */
    private fun isPermanentlyDenied(): Boolean = Shizuku.shouldShowRequestPermissionRationale()

    /** Changes on every install, so Shizuku does not reuse old code. */
    private fun installedVersion(context: Context): Int =
        (context.packageManager.getPackageInfo(context.packageName, 0).lastUpdateTime / 1000)
            .toInt()

    private class Connection : ServiceConnection {
        val service = CompletableFuture<IPrivilegedService>()

        override fun onServiceConnected(name: ComponentName?, binder: IBinder?) {
            if (binder == null) {
                fail()
            } else {
                service.complete(IPrivilegedService.Stub.asInterface(binder))
            }
        }

        override fun onServiceDisconnected(name: ComponentName?) = fail()

        /** No effect once the service has connected: from then on the call reports it. */
        fun fail() {
            service.completeExceptionally(ReadableFailure(STOPPED))
        }
    }

    /**
     * One permission request. The listeners use the Handler on purpose: without
     * it, the API may call them while iterating the list they are removed from.
     */
    private class PermissionRequest(private val code: Int) {
        val answer = CompletableFuture<Unit>()

        private val onAnswer =
            Shizuku.OnRequestPermissionResultListener { answeredCode, _ ->
                if (answeredCode == code) answer.complete(Unit)
            }
        private val onStopped =
            Shizuku.OnBinderDeadListener { answer.completeExceptionally(ReadableFailure(STOPPED)) }
        private val onTimeout =
            Runnable { answer.completeExceptionally(ReadableFailure(NO_ANSWER)) }

        fun send() {
            Shizuku.addRequestPermissionResultListener(onAnswer, mainHandler)
            Shizuku.addBinderDeadListener(onStopped, mainHandler)
            waitAtMost(ANSWER_TIMEOUT_MS)
            try {
                Shizuku.requestPermission(code)
            } catch (e: RuntimeException) {
                answer.completeExceptionally(translate(e))
            }
        }

        fun waitAtMost(timeoutMs: Long) {
            mainHandler.removeCallbacks(onTimeout)
            mainHandler.postDelayed(onTimeout, timeoutMs)
        }

        fun release() {
            mainHandler.removeCallbacks(onTimeout)
            Shizuku.removeRequestPermissionResultListener(onAnswer)
            Shizuku.removeBinderDeadListener(onStopped)
        }
    }
}
