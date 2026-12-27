package dev.hades.heimdall.bridge

import android.content.Context
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.util.Log
import androidx.core.content.ContextCompat
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit

/** Sends new saves to Google Drive with the app closed. What to send is decided in Rust. */
internal object DriveSender {
    private const val TOKEN_LIMIT_S = 30L

    init {
        System.loadLibrary(LIBRARY)
    }

    /** In Rust. Blocks until it ends or [Native.stop] is called. Returns a line for the log. */
    external fun send(run: Long, errand: String, answer: String): String?

    fun isOn(context: Context) = DriveCommands.isAuto(context)

    /** Never on a network where the person may pay for it. */
    fun isReady(context: Context): Boolean {
        val networks = context.getSystemService(ConnectivityManager::class.java) ?: return false
        val now = networks.activeNetwork?.let { networks.getNetworkCapabilities(it) }
        return isOn(context) && now != null && isFree(now)
    }

    fun send(context: Context, run: Long, errand: String) {
        val networks = context.getSystemService(ConnectivityManager::class.java) ?: return
        val watch = object : ConnectivityManager.NetworkCallback() {
            override fun onCapabilitiesChanged(network: Network, now: NetworkCapabilities) {
                if (!isFree(now)) Native.stop(run)
            }

            override fun onLost(network: Network) = Native.stop(run)
        }
        networks.registerDefaultNetworkCallback(watch)
        try {
            Log.i(LOG_TAG, "Drive: ${send(run, errand, token(context))}")
        } finally {
            networks.unregisterNetworkCallback(watch)
        }
    }

    /** Without a screen. The answer of [DriveCommands.driveToken], as Rust reads it. */
    private fun token(context: Context): String {
        val answer = CompletableFuture<String>()
        ContextCompat.getMainExecutor(context).execute {
            try {
                val invoke = Invoke(JSObject()) { value, _ -> answer.complete(value ?: "null") }
                NshBridge.driveOf(context).driveToken(invoke)
            } catch (e: RuntimeException) {
                answer.completeExceptionally(e)
            }
        }
        return answer.get(TOKEN_LIMIT_S, TimeUnit.SECONDS)
    }

    private fun isFree(network: NetworkCapabilities) =
        network.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) &&
            network.hasCapability(NetworkCapabilities.NET_CAPABILITY_NOT_METERED) &&
            network.hasCapability(NetworkCapabilities.NET_CAPABILITY_VALIDATED)
}
