package dev.hades.heimdall.bridge

import android.content.Context
import android.os.SystemClock

private const val WIDGETS_EVERY_MS = 1000L

/**
 * Keeps the tile, the widgets and the notifications saying the same as the app.
 * Only for the main thread, where Android runs everything that calls it.
 */
internal object Surfaces {
    /** Not stored: a copy never outlives the process. */
    var copy: CopyGlance? = null
        private set
    var isAppVisible = false
        private set

    /** Saves that this copy got to, the current one included. */
    private val reached = HashSet<String>()
    private var widgetsDrawnAt = 0L

    /** Whether the copy under way still has to get to this save. */
    fun isWaiting(saveId: String): Boolean = copy?.position != null && saveId !in reached

    fun show(context: Context, glance: Glance) {
        Memory(context).glance = glance
        if (copy != null) return
        redraw(context)
        if (!isAppVisible) Notifications.showQuestion(context, glance)
    }

    fun showCopy(context: Context, now: CopyGlance) {
        val before = copy
        if (before == null) reached.clear()
        now.saveId?.let(reached::add)
        copy = now
        SyncTile.redraw()
        // Each drawing carries every size of every widget, too much for each step of the bar.
        val isSameSave = before?.title == now.title && before?.position == now.position
        val sinceDrawn = SystemClock.elapsedRealtime() - widgetsDrawnAt
        if (!isSameSave || sinceDrawn >= WIDGETS_EVERY_MS) redrawWidgets(context)
        CopyService.show(context)
    }

    /** With the app on the screen, the panel already tells the result. */
    fun endCopy(context: Context, result: Glance?) {
        copy = null
        CopyService.end()
        Notifications.endCopy(context)
        // The one from before the copy no longer holds.
        if (result != null) {
            Memory(context).glance = result
            if (!isAppVisible) Notifications.showResult(context, result)
        }
        redraw(context)
    }

    fun onAppVisible(context: Context) {
        isAppVisible = true
        Notifications.clear(context)
    }

    fun onAppLeft(context: Context) {
        isAppVisible = false
        if (copy == null) Memory(context).glance?.let { Notifications.showQuestion(context, it) }
    }

    private fun redraw(context: Context) {
        SyncTile.redraw()
        redrawWidgets(context)
    }

    private fun redrawWidgets(context: Context) {
        widgetsDrawnAt = SystemClock.elapsedRealtime()
        Widgets.redraw(context)
    }
}
