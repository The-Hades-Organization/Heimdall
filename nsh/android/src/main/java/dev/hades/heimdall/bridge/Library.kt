package dev.hades.heimdall.bridge

/** What Native Shell calls the library with the Rust of the app. */
internal const val LIBRARY = "nsh"

/** Sending to somewhere else than the other phone, with the app closed. */
internal typealias Away = DriveSender
