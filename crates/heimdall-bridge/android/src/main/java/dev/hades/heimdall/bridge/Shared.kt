package dev.hades.heimdall.bridge

import android.content.Context
import android.os.Build
import android.provider.Settings
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

internal const val LOG_TAG = "Heimdall"

/** Message ready for the person to read. */
internal class ReadableFailure(message: String, cause: Throwable? = null) :
    Exception(message, cause)

/** Threads for work that must stay off the main one. Lives as long as the process. */
internal val background: ExecutorService = Executors.newCachedThreadPool()

internal fun phoneName(context: Context): String =
    Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)
        ?.takeUnless { it.isBlank() }
        ?: Build.MODEL
