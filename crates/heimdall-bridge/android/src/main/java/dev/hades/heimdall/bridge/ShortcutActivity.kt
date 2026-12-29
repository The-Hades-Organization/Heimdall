package dev.hades.heimdall.bridge

import android.app.Activity
import android.app.PendingIntent
import android.content.Context
import android.content.Intent
import android.os.Bundle
import android.os.SystemClock

/**
 * What the tile and the buttons outside the app open. It notes the press and gives
 * way to the app. An extra in the intent of the app itself would not do: Android
 * delivers that intent again when it recreates the activity, and a new one may come
 * before the interface is there to hear it.
 */
class ShortcutActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        pressedAt = SystemClock.elapsedRealtime()
        startActivity(appIntent(this))
        finish()
    }

    internal companion object {
        /** Later than this, the person opened the app for something else. */
        private const val PRESS_LIFE_MS = 60_000L

        private var pressedAt: Long? = null

        /** True once for each press. */
        fun takePress(): Boolean {
            val at = pressedAt ?: return false
            pressedAt = null
            return SystemClock.elapsedRealtime() - at < PRESS_LIFE_MS
        }

        fun intent(context: Context): Intent =
            Intent(context, ShortcutActivity::class.java).addFlags(Intent.FLAG_ACTIVITY_NEW_TASK)

        fun press(context: Context): PendingIntent = pending(context, intent(context))

        /** Only opens the app. */
        fun openApp(context: Context): PendingIntent = pending(context, appIntent(context))

        /**
         * The one that launchers send, without the package that Android adds here: to some
         * versions of Android that is another intent, worth another screen over the open one.
         */
        fun appIntent(context: Context): Intent = checkNotNull(
            context.packageManager.getLaunchIntentForPackage(context.packageName),
        ) { "the app has no main activity" }
            .setPackage(null)
            .addFlags(Intent.FLAG_ACTIVITY_SINGLE_TOP)

        private fun pending(context: Context, intent: Intent): PendingIntent =
            PendingIntent.getActivity(context, 0, intent, PendingIntent.FLAG_IMMUTABLE)
    }
}
