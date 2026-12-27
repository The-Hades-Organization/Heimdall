package dev.hades.heimdall.bridge

import android.Manifest
import android.content.Context
import android.content.pm.PackageManager
import android.os.Build
import android.provider.Settings
import androidx.core.content.ContextCompat
import java.util.concurrent.ExecutorService
import java.util.concurrent.Executors

internal const val LOG_TAG = "Heimdall"

/** Message ready for the person to read. */
internal class ReadableFailure(message: String, cause: Throwable? = null) :
    Exception(message, cause)

/** Threads for work that must stay off the main one. Lives as long as the process. */
internal val background: ExecutorService = Executors.newCachedThreadPool()

/** The first version that asks the person before an app talks to other devices. */
private const val ANDROID_17 = 37

internal fun localNetworkAllowed(context: Context): Boolean =
    Build.VERSION.SDK_INT < ANDROID_17 ||
        ContextCompat.checkSelfPermission(context, Manifest.permission.ACCESS_LOCAL_NETWORK) ==
        PackageManager.PERMISSION_GRANTED

internal fun phoneName(context: Context): String =
    Settings.Global.getString(context.contentResolver, Settings.Global.DEVICE_NAME)
        ?.takeUnless { it.isBlank() }
        ?: Build.MODEL
