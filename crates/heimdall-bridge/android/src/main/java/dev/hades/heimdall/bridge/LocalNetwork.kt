package dev.hades.heimdall.bridge

import android.content.Context
import android.content.res.Configuration
import android.net.ConnectivityManager
import android.net.Network
import android.net.NetworkCapabilities
import android.net.nsd.NsdManager
import android.net.nsd.NsdServiceInfo
import android.net.wifi.WifiManager
import android.os.Build
import android.os.Handler
import android.os.Looper
import android.util.Log
import androidx.annotation.MainThread
import java.net.Inet6Address
import java.net.InetAddress
import java.net.NetworkInterface
import java.util.concurrent.CompletableFuture

private const val NO_NETWORK_SERVICE =
    "O Android não respondeu ao pedido de rede. Reinicie o celular e tente de novo."

/** Takes the place of one that got stuck. Only for the main thread, like the two below. */
private var freshManager: NsdManager? = null

@MainThread
internal fun nsdManager(context: Context): NsdManager =
    freshManager
        ?: context.applicationContext.getSystemService(NsdManager::class.java)
        ?: throw ReadableFailure(NO_NETWORK_SERVICE)

/**
 * Before Android 14, a manager resolves one service at a time, with no time limit and
 * no way to stop: a service that is gone would hold back all the next ones. Android
 * keeps one manager for each context, so a new context brings a new one.
 */
@MainThread
internal fun replaceStuck(context: Context, stuck: NsdManager) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) return
    if (nsdManager(context) !== stuck) return
    Log.i(LOG_TAG, "A resolution got stuck")
    freshManager = context.applicationContext
        .createConfigurationContext(Configuration())
        .getSystemService(NsdManager::class.java)
}

/** Of a service already resolved. */
internal fun NsdServiceInfo.addresses(): List<InetAddress> =
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
        hostAddresses
    } else {
        @Suppress("DEPRECATION")
        listOfNotNull(host)
    }

/**
 * Lets two phones find each other on the same network, by mDNS. The announcement
 * carries an id and a port, never the name of the phone.
 */
internal class LocalNetwork(private val context: Context) {
    private companion object {
        const val SERVICE_TYPE = "_heimdall._tcp"
        const val ANNOUNCE_TIMEOUT_MS = 5_000L
        const val FIND_TIMEOUT_MS = 8_000L
        const val RESOLVE_RETRY_MS = 500L

        const val ANNOUNCE_FAILED =
            "O outro celular não consegue encontrar este pela rede. " +
                "Confira se o Wi-Fi está ligado e tente de novo."
        const val FIND_FAILED =
            "O Heimdall não conseguiu procurar o outro celular. " +
                "Confira se o Wi-Fi está ligado e tente de novo."
    }

    private val mainHandler = Handler(Looper.getMainLooper())

    /** Some phones drop mDNS packets unless an app holds this. */
    private val multicast: WifiManager.MulticastLock? by lazy {
        context.getSystemService(WifiManager::class.java)
            ?.createMulticastLock("heimdall")
            ?.apply { setReferenceCounted(false) }
    }

    /** The two below only change on the main thread. */
    private var announcement: Announcement? = null
    private val searches = HashSet<Search>()

    /** Replaces the previous announcement. Completes once other phones can see it. */
    @MainThread
    fun announce(id: String, port: Int): CompletableFuture<Unit> {
        announcement?.end()
        announcement = null
        multicast?.acquire()
        val next = Announcement(discovery(), id, port)
        announcement = next
        return next.ready
    }

    /** `ip:port` of the phone announced as [id]. Empty when not found in time. */
    @MainThread
    fun find(id: String): CompletableFuture<List<String>> {
        multicast?.acquire()
        val search = Search(discovery(), id)
        searches.add(search)
        search.begin()
        return search.addresses
    }

    @MainThread
    fun stop() {
        announcement?.end()
        announcement = null
        searches.toList().forEach { it.end(emptyList()) }
        multicast?.release()
    }

    /**
     * IPv4 addresses on Wi-Fi, cable or this phone's own hotspot. Android does not
     * list the hotspot as a network, so this starts from the interfaces.
     */
    fun addresses(): List<String> {
        val elsewhere = interfacesOutOfReach()
        return NetworkInterface.getNetworkInterfaces()?.toList().orEmpty()
            .filter { it.isUp && !it.isLoopback && !it.isPointToPoint && it.name !in elsewhere }
            .flatMap { it.interfaceAddresses }
            // Mobile data has no broadcast address, even on the interfaces that
            // Android hides from apps.
            .filter { it.broadcast != null }
            .mapNotNull { it.address.hostAddress }
    }

    /** Mobile data and VPN. A VPN also claims the transport it runs on. */
    private fun interfacesOutOfReach(): Set<String> {
        val networks = connectivity()
        return allNetworks(networks).filterNot { isLocal(networks.getNetworkCapabilities(it)) }
            .mapNotNull { networks.getLinkProperties(it)?.interfaceName }
            .toSet()
    }

    /** The Wi-Fi this phone is connected to, even if it has no internet. */
    fun wifi(): Network? {
        val networks = connectivity()
        return allNetworks(networks).firstOrNull {
            val network = networks.getNetworkCapabilities(it)
            isLocal(network) && network?.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) == true
        }
    }

    private fun connectivity(): ConnectivityManager =
        context.getSystemService(ConnectivityManager::class.java)
            ?: throw ReadableFailure(NO_NETWORK_SERVICE)

    @Suppress("DEPRECATION") // The replacement only reports networks as they change.
    private fun allNetworks(networks: ConnectivityManager): Array<Network> = networks.allNetworks

    private fun isLocal(network: NetworkCapabilities?): Boolean {
        if (network == null || network.hasTransport(NetworkCapabilities.TRANSPORT_VPN)) return false
        return network.hasTransport(NetworkCapabilities.TRANSPORT_WIFI) ||
            network.hasTransport(NetworkCapabilities.TRANSPORT_ETHERNET)
    }

    private fun discovery(): NsdManager = nsdManager(context)

    private inner class Announcement(
        private val discovery: NsdManager,
        id: String,
        port: Int,
    ) : NsdManager.RegistrationListener {
        val ready = CompletableFuture<Unit>()
        private val giveUp = Runnable { fail("no answer") }

        init {
            val service = NsdServiceInfo()
            service.serviceName = id
            service.serviceType = SERVICE_TYPE
            service.port = port
            discovery.registerService(service, NsdManager.PROTOCOL_DNS_SD, this)
            mainHandler.postDelayed(giveUp, ANNOUNCE_TIMEOUT_MS)
        }

        @MainThread
        fun end() {
            fail("replaced or stopped")
            try {
                discovery.unregisterService(this)
            } catch (e: IllegalArgumentException) {
                Log.i(LOG_TAG, "The announcement had already ended", e)
            }
        }

        /** No effect once the announcement is up. */
        private fun fail(reason: String) {
            mainHandler.removeCallbacks(giveUp)
            if (ready.completeExceptionally(ReadableFailure(ANNOUNCE_FAILED))) {
                Log.w(LOG_TAG, "Announcement failed: $reason")
            }
        }

        override fun onServiceRegistered(serviceInfo: NsdServiceInfo) {
            mainHandler.removeCallbacks(giveUp)
            ready.complete(Unit)
        }

        override fun onRegistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
            fail("error $errorCode")
        }

        override fun onServiceUnregistered(serviceInfo: NsdServiceInfo) = Unit

        override fun onUnregistrationFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
            Log.w(LOG_TAG, "Could not withdraw the announcement: error $errorCode")
        }
    }

    /** Android calls the listener on a thread of its own; the state stays on the main one. */
    private inner class Search(
        private val discovery: NsdManager,
        private val id: String,
    ) : NsdManager.DiscoveryListener {
        val addresses = CompletableFuture<List<String>>()
        private var resolving = false
        private var resolver: NsdManager? = null
        private val giveUp = Runnable { end(emptyList()) }

        @MainThread
        fun begin() {
            discovery.discoverServices(SERVICE_TYPE, NsdManager.PROTOCOL_DNS_SD, this)
            mainHandler.postDelayed(giveUp, FIND_TIMEOUT_MS)
        }

        @MainThread
        fun end(found: List<String>) {
            if (addresses.complete(found)) close()
        }

        @MainThread
        private fun close() {
            mainHandler.removeCallbacks(giveUp)
            searches.remove(this)
            resolver?.let { replaceStuck(context, it) }
            try {
                discovery.stopServiceDiscovery(this)
            } catch (e: IllegalArgumentException) {
                Log.i(LOG_TAG, "The search had already ended", e)
            }
        }

        override fun onServiceFound(serviceInfo: NsdServiceInfo) {
            mainHandler.post { if (isTheOne(serviceInfo.serviceName)) resolve(serviceInfo) }
        }

        /** Android adds a number to a name that an old announcement still holds. */
        private fun isTheOne(name: String?): Boolean =
            name != null && (name == id || name.startsWith("$id ("))

        /** The same phone may be found once per network; one answer is enough. */
        @MainThread
        private fun resolve(service: NsdServiceInfo) {
            if (resolving || addresses.isDone) return
            resolving = true
            val listener = object : NsdManager.ResolveListener {
                override fun onServiceResolved(serviceInfo: NsdServiceInfo) {
                    val found = reachable(serviceInfo)
                    mainHandler.post {
                        resolver = null
                        if (found.isEmpty()) retry(service) else end(found)
                    }
                }

                override fun onResolveFailed(serviceInfo: NsdServiceInfo, errorCode: Int) {
                    Log.i(LOG_TAG, "Could not resolve the other phone: error $errorCode")
                    mainHandler.post {
                        resolver = null
                        retry(service)
                    }
                }
            }
            @Suppress("DEPRECATION") // The replacement does not exist before Android 14.
            discovery().also { resolver = it }.resolveService(service, listener)
        }

        /** Older versions resolve one service at a time and refuse the rest. */
        @MainThread
        private fun retry(service: NsdServiceInfo) {
            val again = Runnable {
                resolving = false
                resolve(service)
            }
            mainHandler.postDelayed(again, RESOLVE_RETRY_MS)
        }

        override fun onStartDiscoveryFailed(serviceType: String, errorCode: Int) {
            Log.w(LOG_TAG, "The search did not start: error $errorCode")
            mainHandler.post {
                if (addresses.completeExceptionally(ReadableFailure(FIND_FAILED))) close()
            }
        }

        override fun onStopDiscoveryFailed(serviceType: String, errorCode: Int) {
            Log.w(LOG_TAG, "The search did not stop: error $errorCode")
        }

        override fun onDiscoveryStarted(serviceType: String) = Unit

        override fun onDiscoveryStopped(serviceType: String) = Unit

        override fun onServiceLost(serviceInfo: NsdServiceInfo) = Unit
    }

    /** A link-local address means nothing without the interface it came from. */
    private fun reachable(service: NsdServiceInfo): List<String> =
        service.addresses().filterNot { it.isLoopbackAddress || it.isLinkLocalAddress }
            .mapNotNull { host ->
                val text = host.hostAddress ?: return@mapNotNull null
                if (host is Inet6Address) "[$text]:${service.port}" else "$text:${service.port}"
            }
}
