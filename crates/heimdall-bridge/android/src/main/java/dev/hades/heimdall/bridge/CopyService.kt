package dev.hades.heimdall.bridge

import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.IBinder
import android.os.PowerManager
import android.util.Log
import androidx.core.app.ServiceCompat

/**
 * Keeps Android from stopping the copy once the app leaves the screen. The copy
 * itself runs in Rust. The type is `connectedDevice`, for a device on the local
 * network, because `dataSync` may be refused after six hours in a day.
 */
class CopyService : Service() {
    private lateinit var wakeLock: PowerManager.WakeLock

    override fun onBind(intent: Intent?): IBinder? = null

    override fun onCreate() {
        super.onCreate()
        wakeLock = getSystemService(PowerManager::class.java)
            .newWakeLock(PowerManager.PARTIAL_WAKE_LOCK, "heimdall:copy")
        wakeLock.setReferenceCounted(false)
    }

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        isStarting = false
        val copy = Surfaces.copy
        // Android crashes the app if a service it started does not get here, even
        // when the copy ended in the meantime.
        val notification = Notifications.progress(this, copy ?: lastCopy ?: return stopNow())
        try {
            val type = ServiceInfo.FOREGROUND_SERVICE_TYPE_CONNECTED_DEVICE
            ServiceCompat.startForeground(this, Notifications.COPY, notification, type)
        } catch (e: IllegalStateException) {
            Log.w(LOG_TAG, "Android refused the foreground service", e)
            return stopNow()
        }
        if (copy == null) return stopNow()
        running = this
        stayAwake()
        return START_NOT_STICKY
    }

    private fun update(copy: CopyGlance) {
        Notifications.updateCopy(this, copy)
        stayAwake()
    }

    private fun stayAwake() = wakeLock.acquire(LONGEST_SILENCE_MS)

    private fun stopNow(): Int {
        running = null
        wakeLock.release()
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        stopSelf()
        return START_NOT_STICKY
    }

    /**
     * The person closed the app from the recent apps. Where the copy outlives that, this goes
     * on with its notification until the copy ends, and Android spares the process meanwhile.
     */
    override fun onTaskRemoved(rootIntent: Intent?) {
        if (OUTLIVES_ITS_SCREEN) return
        // These have a task of their own, and leaving it is not closing the app.
        when (rootIntent?.component?.className) {
            ShortcutActivity::class.java.name, ChoiceActivity::class.java.name -> return
        }
        Surfaces.endCopy(this, null)
    }

    /** No limit for this type up to Android 17, but others already got one. */
    override fun onTimeout(startId: Int, fgsType: Int) {
        stopNow()
    }

    override fun onDestroy() {
        running = null
        wakeLock.release()
        super.onDestroy()
    }

    internal companion object {
        /** No step of a copy goes this long without news. */
        private const val LONGEST_SILENCE_MS = 10 * 60 * 1000L

        private var running: CopyService? = null
        private var isStarting = false
        private var lastCopy: CopyGlance? = null

        /** Starts the service, or updates it. */
        fun show(context: Context) {
            val copy = Surfaces.copy ?: return
            lastCopy = copy
            running?.let { return it.update(copy) }
            if (isStarting) return
            try {
                context.startForegroundService(Intent(context, CopyService::class.java))
                isStarting = true
            } catch (e: IllegalStateException) {
                // Already in the background. The copy goes on for as long as Android lets it.
                Log.w(LOG_TAG, "Android refused to start the service", e)
            }
        }

        /** While it starts there is no one to stop: [onStartCommand] will see to it. */
        fun end() {
            running?.stopNow()
        }
    }
}
