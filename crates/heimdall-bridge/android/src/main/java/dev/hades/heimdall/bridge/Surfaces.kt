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
    /** The list of the copy under way: the stored one no longer has what it got to. */
    var copyGlance: Glance? = null
        private set
    var isAppVisible = false
        private set

    /** Saves that this copy got to, the current one included. */
    private var reached: Set<String> = setOf()

    /** The list stored during this copy. Null when it has to be stored again. */
    private var keptList: String? = null
    private var widgetsDrawnAt = 0L

    /** Whether the copy under way still has to get to this save. */
    fun isWaiting(saveId: String): Boolean = copy?.position != null && saveId !in reached

    fun hasReached(saveId: String): Boolean = copy != null && saveId in reached

    fun show(context: Context, glance: Glance) {
        Memory(context).glance = glance
        keptList = null
        if (copy != null) return
        redraw(context)
        if (!isAppVisible) Notifications.showQuestion(context, glance)
    }

    /** [kept] is what to find if the copy never ends: the saves it got to are unknown. */
    fun showCopy(
        context: Context,
        now: CopyGlance,
        shown: Glance,
        kept: Glance?,
        reachedNow: Set<String>,
    ) {
        // The other phone may have started it, with this app out of the screen.
        AheadJob.halt()
        val before = copy
        val isSameList = copyGlance?.listText == shown.listText
        copy = now
        copyGlance = shown
        reached = reachedNow
        if (kept != null && kept.listText != keptList) {
            Memory(context).glance = kept
            keptList = kept.listText
        }
        SyncTile.redraw()
        // Each drawing carries every size of every widget, too much for each step of the bar.
        val isSameSave = before?.title == now.title && before?.position == now.position
        val sinceDrawn = SystemClock.elapsedRealtime() - widgetsDrawnAt
        if (!isSameSave || !isSameList || sinceDrawn >= WIDGETS_EVERY_MS) redrawWidgets(context)
        CopyService.show(context)
    }

    /** With the app on the screen, the panel already tells the result. */
    fun endCopy(context: Context, result: Glance?) {
        copy = null
        copyGlance = null
        keptList = null
        CopyService.end()
        Notifications.endCopy(context)
        // Without a result, what is stored already doubts the saves that the copy got to.
        if (result != null) {
            Memory(context).glance = result
            if (!isAppVisible) Notifications.showResult(context, result)
        }
        redraw(context)
    }

    fun onAppVisible(context: Context) {
        isAppVisible = true
        AheadJob.halt()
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
