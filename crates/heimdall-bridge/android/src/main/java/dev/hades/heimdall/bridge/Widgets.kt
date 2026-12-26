package dev.hades.heimdall.bridge

import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.os.Build
import android.os.Bundle
import android.util.Log
import android.util.SizeF
import android.widget.RemoteViews

/** `WidgetKind` in `heimdall-types`. */
internal enum class WidgetKind(val id: String, val provider: HeimdallWidget) {
    ADAPTIVE("adaptive", SyncWidget()),
    SYNC("sync", SyncButtonWidget()),
    GAME("game", GameWidget()),
    GAMES("games", GamesWidget()),
    SAVES("saves", SavesWidget()),
    SAVE("save", SaveWidget()),
}

/** A drawing and the least space, in dp, that it takes. [draw] gets the height there is. */
internal class Variant(val width: Int, val height: Int, val draw: (Int) -> RemoteViews)

/**
 * Plain `RemoteViews`: Glance would bring the Compose runtime, WorkManager and
 * DataStore. The providers keep no state, so [WidgetKind] can hold one of each.
 */
abstract class HeimdallWidget : AppWidgetProvider() {
    /** Every drawing of the widget with this id, the smallest first. */
    internal abstract fun variants(scene: Scene, id: Int): List<Variant>

    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        update(context, manager, ids)
    }

    override fun onAppWidgetOptionsChanged(
        context: Context,
        manager: AppWidgetManager,
        id: Int,
        options: Bundle,
    ) {
        // From Android 12 on, the launcher already has the drawing of each size.
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.S) {
            update(context, manager, intArrayOf(id))
        }
    }

    override fun onDeleted(context: Context, ids: IntArray) {
        Memory(context).forgetChoices(ids)
    }

    internal fun update(context: Context, manager: AppWidgetManager, ids: IntArray) {
        if (ids.isEmpty()) return
        val scene = Scene(context)
        for (id in ids) {
            try {
                manager.updateAppWidget(id, draw(manager, id, variants(scene, id)))
            } catch (e: RuntimeException) {
                // A widget that Android refuses must not take the copy down with the app.
                Log.e(LOG_TAG, "Could not draw a widget", e)
            }
        }
    }

    private fun draw(manager: AppWidgetManager, id: Int, variants: List<Variant>): RemoteViews {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            return RemoteViews(
                variants.associate {
                    SizeF(it.width.toFloat(), it.height.toFloat()) to it.draw(it.height)
                },
            )
        }
        val options = manager.getAppWidgetOptions(id)
        // The size in portrait. Both are zero until the launcher tells them.
        val width = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH)
        val height = options.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT)
        val variant = variants.filter { it.width <= width && it.height <= height }
            .maxByOrNull { it.width * it.height }
            ?: variants.first()
        return variant.draw(maxOf(height, variant.height))
    }
}

internal object Widgets {
    fun redraw(context: Context) {
        val manager = AppWidgetManager.getInstance(context)
        for (kind in WidgetKind.entries) {
            kind.provider.update(context, manager, ids(context, manager, kind))
        }
    }

    /** The kinds on some home screen. */
    fun added(context: Context): List<WidgetKind> {
        val manager = AppWidgetManager.getInstance(context)
        return WidgetKind.entries.filter { ids(context, manager, it).isNotEmpty() }
    }

    /** Whether the launcher took the request. It never tells a refusal. */
    fun add(context: Context, kind: WidgetKind): Boolean {
        val manager = AppWidgetManager.getInstance(context)
        return manager.isRequestPinAppWidgetSupported &&
            manager.requestPinAppWidget(component(context, kind), null, null)
    }

    /** Null when the widget is not one of Heimdall. */
    fun kindOf(context: Context, id: Int): WidgetKind? {
        val provider = AppWidgetManager.getInstance(context).getAppWidgetInfo(id)?.provider
        return WidgetKind.entries.find { component(context, it) == provider }
    }

    private fun ids(context: Context, manager: AppWidgetManager, kind: WidgetKind): IntArray =
        manager.getAppWidgetIds(component(context, kind))

    private fun component(context: Context, kind: WidgetKind) =
        ComponentName(context, kind.provider.javaClass)
}
