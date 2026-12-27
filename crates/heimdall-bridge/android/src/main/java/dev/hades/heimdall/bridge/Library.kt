package dev.hades.heimdall.bridge

/** What Tauri calls the library with the Rust of the app. Each interface has its own. */
internal const val LIBRARY = "heimdall_app_lib"

/** Tauri ends the process with its last activity, and the copy with it. */
internal const val OUTLIVES_ITS_SCREEN = false
