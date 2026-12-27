package dev.hades.heimdall.bridge

/** What Native Shell calls the library with the Rust of the app. */
internal const val LIBRARY = "nsh"

/** Rust goes on in the process for as long as Android keeps it. */
internal const val OUTLIVES_ITS_SCREEN = true

/** Sending to somewhere else than the other phone, with the app closed. */
internal typealias Away = DriveSender
