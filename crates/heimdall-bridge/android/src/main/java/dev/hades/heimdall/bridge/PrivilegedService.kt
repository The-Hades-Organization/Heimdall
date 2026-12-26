package dev.hades.heimdall.bridge

import android.content.Context
import android.os.Build
import androidx.annotation.Keep
import kotlin.system.exitProcess

/**
 * Runs with the shell uid, in a process created by Shizuku. It takes nothing
 * from the app: the folders it reads are fixed in Rust.
 */
class PrivilegedService() : IPrivilegedService.Stub() {
    /** Shizuku 13 or newer prefers this constructor. */
    @Keep
    constructor(context: Context) : this() {
        PrivilegedCore.context = context
    }

    override fun readSaves(): String {
        PrivilegedCore.load()
        return PrivilegedCore.read() ?: throw IllegalStateException("Rust returned no text")
    }

    override fun destroy() {
        exitProcess(0)
    }
}

internal object PrivilegedCore {
    private const val LIBRARY = "heimdall_privileged"
    private var loaded = false

    @Volatile
    var context: Context? = null

    /** JSON of `Reply<Snapshot>`; null only if the virtual machine runs out of memory. */
    @JvmStatic
    external fun read(): String?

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
