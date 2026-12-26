package dev.hades.heimdall.bridge

import android.content.Context

/**
 * Keeps the tile, the widget and the notifications saying the same as the app.
 * Only for the main thread, where Android runs everything that calls it.
 */
internal object Surfaces {
    /** Not stored: a copy never outlives the process. */
    var copy: CopyGlance? = null
        private set
    var isAppVisible = false
        private set

    fun show(context: Context, glance: Glance) {
        Memory(context).glance = glance
        if (copy != null) return
        redraw(context)
        if (!isAppVisible) Notifications.showQuestion(context, glance)
    }

    fun showCopy(context: Context, now: CopyGlance) {
        copy = now
        redraw(context)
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
        SyncWidget.redraw(context)
    }
}
