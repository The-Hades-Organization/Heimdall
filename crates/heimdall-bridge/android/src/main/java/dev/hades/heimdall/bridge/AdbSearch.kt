package dev.hades.heimdall.bridge

import android.content.Context
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.annotation.MainThread
import java.io.IOException
import java.net.BindException
import java.net.InetSocketAddress
import java.net.NetworkInterface
import java.net.ServerSocket
import java.util.concurrent.CompletableFuture

/**
 * Looks for the port of an ADB service of this same phone, by mDNS, and keeps
 * watching it until [end]. Other phones on the network announce the same type,
 * and answers about a service that is gone are common, so each one is checked.
 *
 * Android calls the listeners on a thread of its own; the state stays on the main
 * one, and so do the calls to [onPort], which gets null when the port closes.
 */
internal class AdbSearch(
    private val context: Context,
    private val type: String,
    private val onPort: (Int?) -> Unit,
) : NsdManager.DiscoveryListener {
    private val discovery = nsdManager(context)
    private val mainHandler = Handler(Looper.getMainLooper())
    private val candidates = HashMap<String, Candidate>()
    private var port: Int? = null
    private var isOver = false

    @MainThread
    fun begin() {
        if (!isOver) discovery.discoverServices(type, NsdManager.PROTOCOL_DNS_SD, this)
    }

    @MainThread
    fun end() {
        if (isOver) return
        isOver = true
        candidates.values.forEach { it.drop() }
        candidates.clear()
        try {
            discovery.stopServiceDiscovery(this)
        } catch (e: IllegalArgumentException) {
            Log.i(LOG_TAG, "The search for $type had already ended", e)
        }
    }

    @MainThread
    private fun report(next: Int?) {
        if (isOver || next == port) return
        port = next
        onPort(next)
    }

    override fun onServiceFound(serviceInfo: NsdServiceInfo) {
        mainHandler.post {
            if (!isOver && serviceInfo.serviceName !in candidates) {
                val candidate = Candidate(serviceInfo)
                candidates[serviceInfo.serviceName] = candidate
                candidate.resolve()
            }
        }
    }

    override fun onServiceLost(serviceInfo: NsdServiceInfo) {
        mainHandler.post { candidates.remove(serviceInfo.serviceName)?.drop() }
    }

    override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
        Log.w(LOG_TAG, "The search for $type did not start: error $errorCode")
        mainHandler.postDelayed(::begin, RETRY_MS)
    }

    override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
        Log.w(LOG_TAG, "The search for $type did not stop: error $errorCode")
    }

    override fun onDiscoveryStarted(serviceType: String) = Unit

    override fun onDiscoveryStopped(serviceType: String) = Unit

    /** One announced service. Everything but the listener runs on the main thread. */
    private inner class Candidate(private val service: NsdServiceInfo) {
        private var isDropped = false
        private var openPort: Int? = null
        private var resolution: NsdManager.ResolveListener? = null
        private var patience = RESOLVE_LIMIT_MS

        fun drop() {
            isDropped = true
            close()
            val pending = resolution ?: return
            // Older versions cannot stop one: see [replaceStuck].
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return
            try {
                discovery.stopServiceResolution(pending)
            } catch (e: IllegalArgumentException) {
                Log.i(LOG_TAG, "The service had already been resolved", e)
            }
        }

        fun resolve() {
            val listener = object : NsdManager.ResolveListener {
                override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
                    val found = serviceInfo.port.takeIf { isHere(serviceInfo) && isOpen(it) }
                    settle(this) { if (found == null) later(::resolve) else accept(found) }
                }

                /** Older versions resolve one service at a time and refuse the rest. */
                override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                    settle(this) { later(::resolve) }
                }
            }
            val resolver = nsdManager(context)
            resolution = listener
            @Suppress("DEPRECATION") // The replacement does not exist before Android 14.
            resolver.resolveService(service, listener)
            if (Build.VERSION.SDK_INT < Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
                mainHandler.postDelayed({ giveUp(listener, resolver) }, patience)
            }
        }

        /** Even after [drop], for the sake of the next searches. */
        private fun giveUp(listener: NsdManager.ResolveListener, resolver: NsdManager) {
            if (resolution !== listener) return
            replaceStuck(context, resolver)
            patience *= 2
            settle(listener) { later(::resolve) }
        }

        private fun settle(listener: NsdManager.ResolveListener, next: () -> Unit) {
            mainHandler.post {
                if (resolution !== listener) return@post
                resolution = null
                if (!isDropped) next()
            }
        }

        private fun accept(found: Int) {
            openPort = found
            report(found)
            watch(found)
        }

        private fun watch(found: Int) {
            later {
                background.execute {
                    val isStillOpen = isOpen(found)
                    mainHandler.post { if (!isDropped) checked(found, isStillOpen) }
                }
            }
        }

        private fun checked(found: Int, isStillOpen: Boolean) {
            if (isStillOpen) return watch(found)
            close()
            resolve()
        }

        private fun close() {
            if (openPort != null && openPort == port) report(null)
            openPort = null
        }

        private fun later(action: () -> Unit) {
            mainHandler.postDelayed({ if (!isDropped) action() }, RETRY_MS)
        }
    }

    internal companion object {
        const val CONNECT = "_adb-tls-connect._tcp"
        const val PAIRING = "_adb-tls-pairing._tcp"
        private const val RETRY_MS = 500L
        private const val FIND_TIMEOUT_MS = 4_000L
        private const val RESOLVE_LIMIT_MS = 2_000L

        /** Null when Wireless debugging is off or does not show up in time. */
        @MainThread
        fun findPort(context: Context): CompletableFuture<Int?> {
            val found = CompletableFuture<Int?>()
            val search = AdbSearch(context, CONNECT) { if (it != null) found.complete(it) }
            val handler = Handler(Looper.getMainLooper())
            val giveUp = Runnable { found.complete(null) }
            found.whenComplete { _, _ ->
                handler.removeCallbacks(giveUp)
                search.end()
            }
            handler.postDelayed(giveUp, FIND_TIMEOUT_MS)
            search.begin()
            return found
        }

        private fun isHere(service: NsdServiceInfo): Boolean =
            try {
                val own = NetworkInterface.getNetworkInterfaces()?.toList().orEmpty()
                    .flatMap { it.inetAddresses.toList() }
                service.addresses().any { it in own }
            } catch (e: IOException) {
                Log.w(LOG_TAG, "Could not list the addresses of this phone", e)
                false
            }

        /**
         * Whether something on this phone listens on [port]. Connecting would tell
         * too, but would use up the only try of a pairing window.
         */
        private fun isOpen(port: Int): Boolean =
            try {
                ServerSocket().use { it.bind(InetSocketAddress("127.0.0.1", port)) }
                false
            } catch (_: BindException) {
                true
            } catch (e: IOException) {
                Log.w(LOG_TAG, "Could not check port $port", e)
                false
            }
    }
}
