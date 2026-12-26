package dev.hades.heimdall.bridge

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.content.Context
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationCompat.ProgressStyle

/** Without the permission, Android drops them and nothing else changes. */
internal object Notifications {
    const val COPY = 1
    private const val QUESTION = 2
    private const val RESULT = 3

    private const val COPY_CHANNEL = "copy"
    private const val ANSWER_CHANNEL = "answer"

    /** Takes the question away when there is none left. */
    fun showQuestion(context: Context, glance: Glance) {
        if (!glance.isQuestion) return manager(context).cancel(QUESTION)
        manager(context).cancel(RESULT)
        // The person just left the app and knows about it.
        val question = answer(context, glance).setSilent(true).build()
        manager(context).notify(QUESTION, question)
    }

    fun showResult(context: Context, glance: Glance) {
        manager(context).notify(RESULT, answer(context, glance).build())
    }

    fun clear(context: Context) {
        manager(context).cancel(QUESTION)
        manager(context).cancel(RESULT)
    }

    /** Shown without the service too, if Android refused to start it. */
    fun endCopy(context: Context) = manager(context).cancel(COPY)

    fun updateCopy(context: Context, copy: CopyGlance) {
        manager(context).notify(COPY, progress(context, copy))
    }

    /** One segment for each save; before Android 16 it becomes an ordinary bar. */
    fun progress(context: Context, copy: CopyGlance): Notification {
        val bar = ProgressStyle()
            .setProgress(copy.progress)
            .setProgressIndeterminate(copy.segments.isEmpty())
        copy.segments.forEach { bar.addProgressSegment(ProgressStyle.Segment(it)) }
        return base(context, COPY_CHANNEL)
            .setContentTitle(copy.title)
            .setContentText(copy.position)
            .setStyle(bar)
            .setCategory(NotificationCompat.CATEGORY_PROGRESS)
            .setOngoing(true)
            .setOnlyAlertOnce(true)
            .setShowWhen(false)
            // Android may otherwise hold it back for ten seconds.
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()
    }

    private fun answer(context: Context, glance: Glance): NotificationCompat.Builder {
        val builder = base(context, ANSWER_CHANNEL)
            .setContentTitle(glance.title)
            .setContentText(glance.support)
            .setStyle(NotificationCompat.BigTextStyle().bigText(glance.support))
            .setWhen(glance.seenAt)
            .setShowWhen(true)
            .setAutoCancel(true)
        glance.action?.let { builder.addAction(0, it, ShortcutActivity.press(context)) }
        return builder
    }

    private fun base(context: Context, channel: String): NotificationCompat.Builder {
        createChannels(context)
        return NotificationCompat.Builder(context, channel)
            .setSmallIcon(R.drawable.heimdall_mark)
            .setColor(context.getColor(R.color.heimdall_primary))
            .setContentIntent(ShortcutActivity.openApp(context))
    }

    /** Creating them again keeps what the person chose in the system settings. */
    private fun createChannels(context: Context) {
        manager(context).createNotificationChannels(
            listOf(
                NotificationChannel(
                    COPY_CHANNEL,
                    "Cópia em andamento",
                    NotificationManager.IMPORTANCE_LOW,
                ),
                NotificationChannel(
                    ANSWER_CHANNEL,
                    "Resultados e escolhas pendentes",
                    NotificationManager.IMPORTANCE_DEFAULT,
                ),
            ),
        )
    }

    private fun manager(context: Context): NotificationManager =
        context.getSystemService(NotificationManager::class.java)
}
