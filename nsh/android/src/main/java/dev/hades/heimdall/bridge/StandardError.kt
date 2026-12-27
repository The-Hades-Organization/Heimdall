package dev.hades.heimdall.bridge

import android.system.ErrnoException
import android.system.Os
import android.system.OsConstants
import android.util.Log
import java.io.FileInputStream
import kotlin.concurrent.thread

/** Where Rust tells what went wrong. Android throws it away, and only Tauri kept it. */
internal object StandardError {
    /** Once per process, before the library runs, also for the work with the app closed. */
    fun toLog() {
        try {
            val (reading, writing) = Os.pipe()
            Os.dup2(writing, OsConstants.STDERR_FILENO)
            Os.close(writing)
            // It never ends: without a reader, the next failure would stop the work.
            thread(name = "stderr", isDaemon = true) {
                FileInputStream(reading).bufferedReader().forEachLine { Log.w(LOG_TAG, it) }
            }
        } catch (e: ErrnoException) {
            Log.w(LOG_TAG, "What Rust tells will not be here", e)
        }
    }
}
