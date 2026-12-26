package dev.hades.heimdall.bridge

import android.content.Context
import android.os.Build
import androidx.annotation.Keep
import kotlin.system.exitProcess

/**
 * Runs with the shell uid, in a process created by Shizuku. All it takes from
 * the app is the id of a listed backup: the folders are fixed in Rust.
 */
class PrivilegedService() : IPrivilegedService.Stub() {
    private val restoring = Any()

    /** Shizuku 13 or newer prefers this constructor. */
    @Keep
    constructor(context: Context) : this() {
        PrivilegedCore.context = context
    }

    override fun readSaves(): String = text { PrivilegedCore.read() }

    override fun backups(): String = text { PrivilegedCore.backups() }

    override fun restore(backupId: String): String =
        synchronized(restoring) { text { PrivilegedCore.restore(backupId) } }

    /**
     * Shizuku calls this on unbind and when the app dies, and leaves the exit to
     * us. Waiting keeps either one from cutting a restore in half. If Shizuku
     * itself dies, the process ends at once and never gets here.
     */
    override fun destroy() {
        synchronized(restoring) { exitProcess(0) }
    }

    private fun text(call: () -> String?): String {
        PrivilegedCore.load()
        return call() ?: throw IllegalStateException("Rust returned no text")
    }
}

internal object PrivilegedCore {
    private const val LIBRARY = "heimdall_privileged"
    private var loaded = false

    @Volatile
    var context: Context? = null

    /**
     * JSON of `Reply<Snapshot>`. Here and below, null only if the virtual machine
     * runs out of memory.
     */
    @JvmStatic
    external fun read(): String?

    /** JSON of `Reply<Backups>`. */
    @JvmStatic
    external fun backups(): String?

    /** JSON of `Reply<Restored>`. */
    @JvmStatic
    external fun restore(backupId: String): String?

    /**
     * The classloader created by Shizuku has the APK in its native path, so
     * `loadLibrary` should be enough. The fallback loads it straight from the APK.
     */
    @Synchronized
    fun load() {
        if (loaded) return
        try {
            System.loadLibrary(LIBRARY)
        } catch (e: UnsatisfiedLinkError) {
            val apk = context?.applicationInfo?.sourceDir ?: throw translate(e)
            try {
                System.load("$apk!/lib/${Build.SUPPORTED_ABIS[0]}/lib$LIBRARY.so")
            } catch (_: UnsatisfiedLinkError) {
                throw translate(e)
            }
        }
        loaded = true
    }

    /** Binder only carries some exception types to the app; this is one of them. */
    private fun translate(e: UnsatisfiedLinkError) =
        IllegalStateException("The Rust library did not load: ${e.message}")
}
