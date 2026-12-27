package dev.hades.heimdall.bridge

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.net.NetworkCapabilities
import android.net.NetworkRequest
import android.os.Handler
import android.os.Looper
import android.util.Log
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import org.json.JSONObject

/** The library of the app, which Tauri loads too. None of this needs the interface. */
internal object Native {
    init {
        System.loadLibrary("heimdall_app_lib")
    }

    external fun isWorthwhile(folder: String): Boolean

    /** Blocks until the work ends or [stop] is called. Returns a line for the log. */
    external fun prepare(errand: String): String?

    external fun stop()
}

/**
 * Gets the saves ready to be sent while the app is closed. Everything is decided in
 * Rust; this only finds the way to the saves.
 */
class AheadJob : JobService() {
    @Volatile
    private var isStopped = false

    override fun onStartJob(params: JobParameters): Boolean {
        // The person comes first, and the next run is not far.
        if (!Memory(this).worksAhead || isInUse()) return false
        running = this
        background.execute {
            try {
                work()
            } catch (e: Exception) {
                Log.w(LOG_TAG, "Work ahead failed", e)
            } catch (e: LinkageError) {
                Log.e(LOG_TAG, "The library did not load", e)
            }
            mainHandler.post {
                if (running === this) running = null
                if (!isStopped) jobFinished(params, false)
            }
        }
        return true
    }

    /** False because a periodic job comes back by itself. */
    override fun onStopJob(params: JobParameters): Boolean {
        isStopped = true
        halt()
        return false
    }

    private fun work() {
        val folder = dataDir.path
        // First of all, so that Wireless debugging is not turned on for nothing.
        if (!Native.isWorthwhile(folder) || !localNetworkAllowed(this)) return
        val program = PrivilegedSide.program(this)
        PrivilegedSide.createBoxes(this)
        val port = findPort() ?: return
        if (isStopped || isInUse()) return
        val errand = JSONObject()
            .put("folder", folder)
            .put("program", program)
            .put("port", port)
            .put("free", dataDir.usableSpace)
        Log.i(LOG_TAG, "Work ahead: ${Native.prepare(errand.toString())}")
    }

    /** The person allowed this to turn on Wireless debugging, on the same switch. */
    private fun findPort(): Int? {
        val memory = Memory(this)
        if (WirelessDebugging.isOn(this) == true) {
            memory.refusedAhead = false
        } else {
            // On a network it does not trust, Android asks on the screen. Once is enough.
            if (memory.refusedAhead) return null
            val wifi = LocalNetwork(this).wifi() ?: return null
            if (!WirelessDebugging.turnOn(this, wifi)) {
                memory.refusedAhead = true
                return null
            }
        }
        val port = CompletableFuture<Int?>()
        mainHandler.post {
            try {
                AdbSearch.findPort(this).whenComplete { found, _ -> port.complete(found) }
            } catch (e: RuntimeException) {
                port.completeExceptionally(e)
            }
        }
        return port.get(PORT_LIMIT_S, TimeUnit.SECONDS)
    }

    internal companion object {
        private const val JOB = 1
        private const val EVERY_MS = 60 * 60 * 1000L
        private const val PORT_LIMIT_S = 10L

        private val mainHandler = Handler(Looper.getMainLooper())

        @Volatile
        private var running: AheadJob? = null

        private fun isInUse() = Surfaces.isAppVisible || Surfaces.copy != null

        /** The copy of a save already under way in the other program ends by itself. */
        fun halt() {
            if (running != null) Native.stop()
        }

        /** Android keeps the job across restarts; asking again would start its hour over. */
        fun keepScheduled(context: Context) {
            val jobs = context.getSystemService(JobScheduler::class.java) ?: return
            if (!Memory(context).worksAhead) return jobs.cancel(JOB)
            if (jobs.getPendingJob(JOB) != null) return
            // Wireless debugging needs Wi-Fi, but not one with internet.
            val wifi = NetworkRequest.Builder()
                .addTransportType(NetworkCapabilities.TRANSPORT_WIFI)
                .build()
            val job = JobInfo.Builder(JOB, ComponentName(context, AheadJob::class.java))
                .setPeriodic(EVERY_MS)
                .setRequiredNetwork(wifi)
                .setRequiresBatteryNotLow(true)
                .setPersisted(true)
                .build()
            if (jobs.schedule(job) != JobScheduler.RESULT_SUCCESS) {
                Log.w(LOG_TAG, "Android refused the work ahead")
            }
        }
    }
}
