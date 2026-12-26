package dev.hades.heimdall.bridge

import android.app.Notification
import android.app.NotificationChannel
import android.app.NotificationManager
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Build
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationCompat.ProgressStyle
import androidx.core.app.RemoteInput

/** Without the permission, Android drops them and nothing else changes. */
internal object Notifications {
    const val COPY = 1
    private const val QUESTION = 2
    private const val RESULT = 3
    const val PAIRING = 4
    private const val PAIRED = 5

    private const val COPY_CHANNEL = "copy"
    private const val ANSWER_CHANNEL = "answer"
    private const val PAIRING_CHANNEL = "pairing"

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
        manager(context).cancel(PAIRED)
    }

    /** Whether the person can see the notification that takes the code. */
    fun canPair(context: Context): Boolean {
        createChannels(context)
        val channel = manager(context).getNotificationChannel(PAIRING_CHANNEL)
        return manager(context).areNotificationsEnabled() &&
            channel?.importance != NotificationManager.IMPORTANCE_NONE
    }

    fun updatePairing(context: Context, step: PairingStep, problem: String?) {
        manager(context).notify(PAIRING, pairing(context, step, problem))
    }

    /** Only [PairingStep.READY] pops up, over the settings and without closing their window. */
    fun pairing(context: Context, step: PairingStep, problem: String?): Notification {
        val (title, support) = when (step) {
            PairingStep.LOOKING -> "Abra a janela do código" to
                "Em Depuração por Wi-Fi, toque em Parear o dispositivo com um código de " +
                "pareamento e deixe a janela aberta."
            PairingStep.READY -> "Digite o código aqui" to
                "São os 6 números da janela aberta. Não feche a janela."
            PairingStep.PAIRING -> "Pareando" to "Não feche a janela do código."
        }
        val text = listOfNotNull(problem.takeIf { step != PairingStep.PAIRING }, support)
            .joinToString(" ")
        val cancel = pairingIntent(context, PairingService.CANCEL, PendingIntent.FLAG_IMMUTABLE)
        val builder = base(context, PAIRING_CHANNEL)
            .setContentTitle(title)
            .setContentText(text)
            .setStyle(NotificationCompat.BigTextStyle().bigText(text))
            .setOngoing(true)
            .setSilent(step != PairingStep.READY)
            .setShowWhen(false)
            // Android 14 lets the person dismiss it, ongoing or not.
            .setDeleteIntent(cancel)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
        if (step == PairingStep.READY) builder.addAction(replyAction(context))
        if (step != PairingStep.PAIRING) builder.addAction(0, "Cancelar", cancel)
        return builder.build()
    }

    private fun replyAction(context: Context): NotificationCompat.Action {
        // Android writes the reply into the intent. It is explicit and the service is
        // not exported, so nothing else about it can be put to use.
        val mutable =
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) PendingIntent.FLAG_MUTABLE else 0
        val reply = pairingIntent(context, PairingService.REPLY, mutable)
        return NotificationCompat.Action.Builder(0, "Digitar código", reply)
            .addRemoteInput(
                RemoteInput.Builder(PairingService.CODE).setLabel("Código de 6 números").build(),
            )
            .setAllowGeneratedReplies(false)
            .build()
    }

    private fun pairingIntent(context: Context, action: String, flags: Int): PendingIntent {
        val intent = Intent(context, PairingService::class.java).setAction(action)
        return PendingIntent.getService(context, 0, intent, flags)
    }

    /** Gone once the app is on the screen. */
    fun showPaired(context: Context) {
        val text = "Toque para voltar ao Heimdall."
        val paired = base(context, PAIRING_CHANNEL)
            .setContentTitle("Celular pareado")
            .setContentText(text)
            .setAutoCancel(true)
            .build()
        manager(context).notify(PAIRED, paired)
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
                NotificationChannel(
                    PAIRING_CHANNEL,
                    "Pareamento",
                    NotificationManager.IMPORTANCE_HIGH,
                ).apply { setSound(null, null) },
            ),
        )
    }

    private fun manager(context: Context): NotificationManager =
        context.getSystemService(NotificationManager::class.java)
}
