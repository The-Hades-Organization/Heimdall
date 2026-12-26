package dev.hades.heimdall.bridge

import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.os.Build
import android.text.format.DateFormat
import android.view.View
import android.widget.RemoteViews
import androidx.annotation.ColorRes
import java.text.SimpleDateFormat
import java.util.Date
import java.util.Locale

/**
 * Plain `RemoteViews`: Glance would bring the Compose runtime, WorkManager and
 * DataStore to draw three lines and a button.
 */
class SyncWidget : AppWidgetProvider() {
    override fun onUpdate(context: Context, manager: AppWidgetManager, ids: IntArray) {
        manager.updateAppWidget(ids, draw(context))
    }

    private class Look(
        @ColorRes val container: Int,
        @ColorRes val content: Int,
        @ColorRes val button: Int,
        @ColorRes val onButton: Int,
    )

    internal companion object {
        fun isPlaced(context: Context): Boolean = ids(context).isNotEmpty()

        /** Whether the launcher took the request. It never tells a refusal. */
        fun add(context: Context): Boolean {
            val manager = AppWidgetManager.getInstance(context)
            return manager.isRequestPinAppWidgetSupported &&
                manager.requestPinAppWidget(component(context), null, null)
        }

        fun redraw(context: Context) {
            val ids = ids(context)
            if (ids.isEmpty()) return
            AppWidgetManager.getInstance(context).updateAppWidget(ids, draw(context))
        }

        private fun ids(context: Context): IntArray =
            AppWidgetManager.getInstance(context).getAppWidgetIds(component(context))

        private fun component(context: Context) = ComponentName(context, SyncWidget::class.java)

        private fun draw(context: Context): RemoteViews {
            val views = RemoteViews(context.packageName, R.layout.heimdall_widget)
            views.setOnClickPendingIntent(R.id.heimdall_widget, ShortcutActivity.openApp(context))
            views.setOnClickPendingIntent(R.id.heimdall_button, ShortcutActivity.press(context))
            val copy = Surfaces.copy
            if (copy == null) {
                drawGlance(context, views, Memory(context).glance)
            } else {
                drawCopy(context, views, copy)
            }
            return views
        }

        private fun drawCopy(context: Context, views: RemoteViews, copy: CopyGlance) {
            paint(context, views, GlanceTone.ACTION)
            views.setTextViewText(R.id.heimdall_title, copy.title)
            views.setTextOrHide(R.id.heimdall_seen, copy.position)
            views.setTextOrHide(R.id.heimdall_support, null)
            views.setProgressBar(
                R.id.heimdall_progress,
                copy.barLength,
                copy.progress,
                copy.segments.isEmpty(),
            )
            views.setViewVisibility(R.id.heimdall_progress, View.VISIBLE)
            views.setViewVisibility(R.id.heimdall_button, View.GONE)
        }

        private fun drawGlance(context: Context, views: RemoteViews, glance: Glance?) {
            val tone = glance?.tone ?: GlanceTone.QUIET
            paint(context, views, tone)
            views.setTextViewText(R.id.heimdall_title, glance?.title ?: "Heimdall")
            views.setTextOrHide(
                R.id.heimdall_seen,
                if (glance == null) "Abra o app para ver os saves" else seenAt(glance.seenAt),
            )
            views.setTextOrHide(
                R.id.heimdall_support,
                glance?.support?.takeIf { tone == GlanceTone.ACTION || tone == GlanceTone.FAILURE },
            )
            views.setViewVisibility(R.id.heimdall_progress, View.GONE)
            views.setTextOrHide(R.id.heimdall_action, glance?.action)
            views.setViewVisibility(
                R.id.heimdall_button,
                if (glance?.action == null) View.GONE else View.VISIBLE,
            )
            views.setViewVisibility(
                R.id.heimdall_sync,
                if (tone == GlanceTone.ACTION) View.VISIBLE else View.GONE,
            )
        }

        /** With the date, because no one redraws it at midnight. */
        private fun seenAt(milliseconds: Long): String {
            val locale = Locale.forLanguageTag("pt-BR")
            val pattern = DateFormat.getBestDateTimePattern(locale, "dMMMHHmm")
            return "Visto em " + SimpleDateFormat(pattern, locale).format(Date(milliseconds))
        }

        private fun paint(context: Context, views: RemoteViews, tone: GlanceTone) {
            val look = lookOf(tone)
            views.setTint(context, R.id.heimdall_background, "setColorFilter", look.container)
            for (text in listOf(R.id.heimdall_title, R.id.heimdall_seen, R.id.heimdall_support)) {
                views.setTint(context, text, "setTextColor", look.content)
            }
            views.setTint(context, R.id.heimdall_button_shape, "setColorFilter", look.button)
            views.setTint(context, R.id.heimdall_sync, "setColorFilter", look.onButton)
            views.setTint(context, R.id.heimdall_action, "setTextColor", look.onButton)
        }

        /** The same roles as the panel of the app. */
        private fun lookOf(tone: GlanceTone): Look = when (tone) {
            GlanceTone.QUIET -> Look(
                R.color.heimdall_surface_container,
                R.color.heimdall_on_surface,
                R.color.heimdall_secondary_container,
                R.color.heimdall_on_secondary_container,
            )
            GlanceTone.ACTION -> Look(
                R.color.heimdall_primary_container,
                R.color.heimdall_on_primary_container,
                R.color.heimdall_primary,
                R.color.heimdall_on_primary,
            )
            GlanceTone.ATTENTION -> Look(
                R.color.heimdall_tertiary_container,
                R.color.heimdall_on_tertiary_container,
                R.color.heimdall_tertiary,
                R.color.heimdall_on_tertiary,
            )
            GlanceTone.FAILURE -> Look(
                R.color.heimdall_error_container,
                R.color.heimdall_on_error_container,
                R.color.heimdall_error,
                R.color.heimdall_on_error,
            )
        }

        /**
         * From Android 12 on, the launcher follows a change of theme by itself. Before,
         * the color stays until the next update.
         */
        private fun RemoteViews.setTint(
            context: Context,
            view: Int,
            method: String,
            @ColorRes color: Int,
        ) {
            if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
                setColor(view, method, color)
            } else {
                setInt(view, method, context.getColor(color))
            }
        }

        private fun RemoteViews.setTextOrHide(view: Int, text: String?) {
            setTextViewText(view, text)
            setViewVisibility(view, if (text == null) View.GONE else View.VISIBLE)
        }
    }
}
