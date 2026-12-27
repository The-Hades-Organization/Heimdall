package dev.hades.heimdall.bridge

import android.app.job.JobInfo
import android.app.job.JobParameters
import android.app.job.JobScheduler
import android.app.job.JobService
import android.content.ComponentName
import android.content.Context
import android.os.Handler
import android.os.Looper
import android.util.Log
import java.util.concurrent.CompletableFuture
import java.util.concurrent.TimeUnit
import java.util.concurrent.atomic.AtomicLong
import org.json.JSONObject

/** The library of the app, which the interface loads too. None of this needs it. */
internal object Native {
    init {
        System.loadLibrary(LIBRARY)
    }

    /** Whether there is something to do. If not, deletes what earlier runs kept. */
    external fun isWorthwhile(folder: String, free: Long): Boolean

    /**
     * Blocks until the work ends or [stop] is called with the same [run], even if that
     * came first. Returns a line for the log.
     */
    external fun prepare(run: Long, errand: String): String?

    /** Ends that run and all before it. */
    external fun stop(run: Long)
}

/**
 * Gets the saves ready to be sent while the app is closed. Everything is decided in
 * Rust; this only finds the way to the saves.
 */
class AheadJob : JobService() {
    /** Android may start the same object again. Both only change on the main thread. */
    private var run = 0L
    private var isStopped = false

    /** Not while the person uses the app, nor during a copy, which the program does too. */
    override fun onStartJob(params: JobParameters): Boolean {
        // The person comes first, and the next run is not far.
        if (!isWanted(this) || isInUse()) return false
        val started = runs.incrementAndGet()
        run = started
        isStopped = false
        running = this
        background.execute {
            try {
                work(started)
            } catch (e: Exception) {
                Log.w(LOG_TAG, "Work ahead failed", e)
            } catch (e: LinkageError) {
                Log.e(LOG_TAG, "The library did not load", e)
            }
            mainHandler.post {
                if (run != started) return@post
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

    private fun work(run: Long) {
        val folder = dataDir.path
        // First of all, so that Wireless debugging is not turned on for nothing.
        val prepares = Memory(this).worksAhead &&
            Native.isWorthwhile(folder, dataDir.usableSpace)
        val sendsAway = Away.isReady(this)
        if (!(prepares || sendsAway) || !localNetworkAllowed(this)) return
        val program = PrivilegedSide.program(this)
        PrivilegedSide.createBoxes(this)
        val port = findPort() ?: return
        val errand = JSONObject()
            .put("folder", folder)
            .put("program", program)
            .put("port", port)
            .put("name", phoneName(this))
            .put("sends", Memory(this).sendsAhead)
            .toString()
        if (prepares) Log.i(LOG_TAG, "Work ahead: ${Native.prepare(run, errand)}")
        // Stopped before, it ends at once.
        if (sendsAway) Away.send(this, run, errand)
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

        private val runs = AtomicLong()

        @Volatile
        private var running: AheadJob? = null

        private fun isWanted(context: Context) =
            Memory(context).worksAhead || Away.isOn(context)

        private fun isInUse() = Surfaces.isAppVisible || Surfaces.copy != null

        /**
         * For the main thread, as all that starts and ends a run. The copy of a save already under
         * way in the other program ends by itself.
         */
        fun halt() {
            running?.let { Native.stop(it.run) }
        }

        /** Android keeps the job across restarts; asking again would start its hour over. */
        fun keepScheduled(context: Context) {
            val jobs = context.getSystemService(JobScheduler::class.java) ?: return
            if (!isWanted(context)) return jobs.cancel(JOB)
            // Asking for Wi-Fi here would leave out one without internet: Android only
            // looks at the default network, which then is the mobile data. The run itself
            // looks for Wi-Fi, and ends at once without it.
            val job = JobInfo.Builder(JOB, ComponentName(context, AheadJob::class.java))
                .setPeriodic(EVERY_MS)
                .setRequiresBatteryNotLow(true)
                .setPersisted(true)
                .build()
            // One from an earlier version of the app may ask for something else.
            val pending = jobs.getPendingJob(JOB)
            val isSame = pending != null && pending.intervalMillis == job.intervalMillis &&
                pending.requiredNetwork == null && pending.isRequireBatteryNotLow &&
                pending.isPersisted
            if (isSame) return
            if (jobs.schedule(job) != JobScheduler.RESULT_SUCCESS) {
                Log.w(LOG_TAG, "Android refused the work ahead")
            }
        }
    }
}
