package dev.hades.heimdall.bridge

import android.content.Context

/** What Tauri calls the library with the Rust of the app. Each interface has its own. */
internal const val LIBRARY = "heimdall_app_lib"

/** Tauri ends the process with its last activity, and the copy with it. */
internal const val OUTLIVES_ITS_SCREEN = false

/** Sending to somewhere else than the other phone, with the app closed. There is none here. */
@Suppress("UNUSED_PARAMETER")
internal object Away {
    fun isOn(context: Context) = false
    fun isReady(context: Context) = false
    fun send(context: Context, run: Long, errand: String) = Unit
}
