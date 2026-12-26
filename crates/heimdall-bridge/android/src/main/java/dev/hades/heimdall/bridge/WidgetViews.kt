package dev.hades.heimdall.bridge

import android.content.Context
import android.content.Intent
import android.os.Build
import android.view.View
import android.widget.RemoteViews
import androidx.annotation.ColorRes
import androidx.annotation.DrawableRes
import androidx.annotation.LayoutRes

/** A longer list would make the message to the launcher too big. */
private const val MOST_ROWS = 20

/*
 * Pieces that more than one widget draws. A launcher applies a new drawing over the one
 * before, so whatever changes between states has to be set in all of them.
 */

internal fun Scene.views(@LayoutRes layout: Int): RemoteViews =
    RemoteViews(context.packageName, layout)

/**
 * From Android 12 on, the launcher follows a change of theme by itself. Before, the
 * color stays until the next update.
 */
internal fun RemoteViews.setTint(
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

internal fun RemoteViews.paintText(scene: Scene, view: Int, @ColorRes color: Int) =
    setTint(scene.context, view, "setTextColor", color)

internal fun RemoteViews.setIcon(
    scene: Scene,
    view: Int,
    @DrawableRes icon: Int,
    @ColorRes color: Int,
) {
    setImageViewResource(view, icon)
    setTint(scene.context, view, "setColorFilter", color)
}

internal fun RemoteViews.setShape(view: Int, @DrawableRes shape: Int) =
    setInt(view, "setBackgroundResource", shape)

internal fun RemoteViews.show(view: Int, isShown: Boolean) =
    setViewVisibility(view, if (isShown) View.VISIBLE else View.GONE)

internal fun RemoteViews.setTextOrHide(view: Int, text: String?) {
    setTextViewText(view, text)
    show(view, !text.isNullOrEmpty())
}

/** Icon of a game, or a stand-in when it is not on this phone. */
internal fun RemoteViews.setGameIcon(scene: Scene, view: Int, packageName: String) {
    val picture = InstalledGames.picture(scene.context, packageName)
    if (picture == null) {
        setImageViewResource(view, R.drawable.heimdall_game)
    } else {
        setImageViewBitmap(view, picture)
    }
}

internal fun RemoteViews.setCopyBar(copy: CopyGlance?) {
    show(R.id.heimdall_progress, copy != null)
    if (copy != null) {
        val isUnknown = copy.segments.isEmpty()
        setProgressBar(R.id.heimdall_progress, copy.barLength, copy.progress, isUnknown)
    }
}

/** Tapping outside the button only opens the app. */
internal fun RemoteViews.openAppOnTap(scene: Scene) =
    setOnClickPendingIntent(R.id.heimdall_widget, ShortcutActivity.openApp(scene.context))

/** For the widgets that are a button as a whole. */
internal fun RemoteViews.pressOnTap(scene: Scene) {
    val intent = if (scene.action == null) {
        ShortcutActivity.openApp(scene.context)
    } else {
        ShortcutActivity.press(scene.context)
    }
    setOnClickPendingIntent(R.id.heimdall_widget, intent)
    setContentDescription(R.id.heimdall_widget, scene.spoken)
}

/** The button of the layouts, with only the icon when `label` is null. */
internal fun RemoteViews.setButton(scene: Scene, label: String?) {
    show(R.id.heimdall_button, scene.action != null)
    setShape(R.id.heimdall_button, scene.look.button)
    setIcon(scene, R.id.heimdall_button_icon, scene.buttonIcon, scene.look.onButton)
    setTextOrHide(R.id.heimdall_button_text, label)
    paintText(scene, R.id.heimdall_button_text, scene.look.onButton)
    setContentDescription(R.id.heimdall_button, scene.action)
    setOnClickPendingIntent(R.id.heimdall_button, ShortcutActivity.press(scene.context))
}

/** Title, time and progress, in the colors of `look`. */
internal fun RemoteViews.setSentence(scene: Scene, look: Look, title: String, seen: String?) {
    setTextViewText(R.id.heimdall_title, title)
    setTextOrHide(R.id.heimdall_seen, seen)
    paintText(scene, R.id.heimdall_title, look.content)
    paintText(scene, R.id.heimdall_seen, look.content)
    setCopyBar(scene.copy)
}

/** Fills the list. Before Android 12 it does not scroll, and takes the `fit` first rows. */
internal fun RemoteViews.setRows(scene: Scene, rows: List<RemoteViews>, fit: Int) {
    if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
        val items = RemoteViews.RemoteCollectionItems.Builder().setViewTypeCount(1)
        rows.take(MOST_ROWS).forEachIndexed { index, row ->
            // The template opens the app for all of them, so there is nothing to add to it.
            row.setOnClickFillInIntent(R.id.heimdall_row, Intent())
            items.addItem(index.toLong(), row)
        }
        setRemoteAdapter(R.id.heimdall_list, items.build())
        setPendingIntentTemplate(R.id.heimdall_list, ShortcutActivity.openApp(scene.context))
        return
    }
    show(R.id.heimdall_list, false)
    show(R.id.heimdall_rows, true)
    setFewRows(scene, rows, fit, "saves")
}

/** The last place tells how many were left out. */
internal fun RemoteViews.setFewRows(
    scene: Scene,
    rows: List<RemoteViews>,
    fit: Int,
    things: String,
) {
    removeAllViews(R.id.heimdall_rows)
    val shown = if (rows.size <= fit) rows.size else maxOf(fit - 1, 0)
    for (row in rows.take(shown)) addView(R.id.heimdall_rows, row)
    val left = rows.size - shown
    if (left == 0 || fit == 0) return
    val more = scene.views(R.layout.heimdall_row_more)
    val text = if (shown == 0) "$left $things" else "Mais $left $things"
    more.setTextViewText(R.id.heimdall_name, text)
    paintText(scene, R.id.heimdall_name, scene.look.content)
    addView(R.id.heimdall_rows, more)
}

/** One cell, which is a button as a whole. */
internal fun Scene.tiny(@DrawableRes shape: Int, @ColorRes color: Int): RemoteViews {
    val views = views(R.layout.heimdall_tiny)
    views.setShape(R.id.heimdall_widget, shape)
    views.setIcon(this, R.id.heimdall_icon, icon, color)
    val time = seenShort.takeIf { copy == null && glance != null }
    // Large letters leave room for one line: the time, or the word when there is none.
    views.setTextOrHide(R.id.heimdall_title, word.takeIf { !isLarge || time == null })
    views.setTextOrHide(R.id.heimdall_seen, time)
    views.setCopyBar(copy)
    views.paintText(this, R.id.heimdall_title, color)
    views.paintText(this, R.id.heimdall_seen, color)
    views.pressOnTap(this)
    return views
}

/** What to say while there is no list of saves: the sentence of the app and its button. */
internal fun Scene.plain(): RemoteViews {
    val views = views(R.layout.heimdall_widget)
    val content = look.content
    views.setTint(context, R.id.heimdall_background, "setColorFilter", surfaceColor())
    views.setTextViewText(R.id.heimdall_title, title)
    views.setTextOrHide(R.id.heimdall_seen, seen)
    val isUrgent = tone == GlanceTone.ACTION || tone == GlanceTone.FAILURE
    views.setTextOrHide(
        R.id.heimdall_support,
        glance?.support?.takeIf { copy == null && isUrgent },
    )
    for (text in listOf(R.id.heimdall_title, R.id.heimdall_seen, R.id.heimdall_support)) {
        views.paintText(this, text, content)
    }
    views.setCopyBar(copy)
    views.show(R.id.heimdall_button, action != null)
    views.setTint(context, R.id.heimdall_button_shape, "setColorFilter", buttonColor())
    views.setIcon(this, R.id.heimdall_sync, buttonIcon, look.onButton)
    views.setTextViewText(R.id.heimdall_action, action)
    views.paintText(this, R.id.heimdall_action, look.onButton)
    views.openAppOnTap(this)
    views.setOnClickPendingIntent(R.id.heimdall_button, ShortcutActivity.press(context))
    return views
}

@ColorRes
private fun Scene.surfaceColor(): Int = when (look) {
    Look.QUIET -> R.color.heimdall_surface_container
    Look.ACTION -> R.color.heimdall_primary_container
    Look.ATTENTION -> R.color.heimdall_tertiary_container
    Look.FAILURE -> R.color.heimdall_error_container
}

@ColorRes
private fun Scene.buttonColor(): Int = when (look) {
    Look.QUIET -> R.color.heimdall_secondary_container
    Look.ACTION -> R.color.heimdall_primary
    Look.ATTENTION -> R.color.heimdall_tertiary
    Look.FAILURE -> R.color.heimdall_error
}

/** Padding, sentence and the space after it in `heimdall_list`. */
internal const val LIST_HEADER_DP = 84

/** The sentence and the button above a list. */
internal fun RemoteViews.setHeader(scene: Scene, look: Look, title: String, seen: String?) {
    setShape(R.id.heimdall_widget, look.surface)
    setSentence(scene, look, title, seen)
    setButton(scene, scene.verb.takeUnless { scene.isLarge })
    openAppOnTap(scene)
}

internal fun Scene.lines(): List<SaveLine> {
    val lines = games.flatMap { game -> game.saves.map { SaveLine(this, game, it) } }
    // The games come in order, but the save that asks for an action may be in any of them.
    return lines.sortedBy {
        when (it.save.side) {
            GlanceSide.QUESTION -> 0
            GlanceSide.THERE, GlanceSide.HERE -> 1
            GlanceSide.UNKNOWN -> 2
            GlanceSide.SAME -> 3
        }
    }
}

/** What the rows have in common. */
internal fun RemoteViews.setSave(scene: Scene, line: SaveLine) {
    setGameIcon(scene, R.id.heimdall_game_icon, line.game.packageName)
    setTextViewText(R.id.heimdall_name, line.save.name)
    setContentDescription(R.id.heimdall_row, line.spoken)
}

internal fun RemoteViews.setSideIcon(scene: Scene, line: SaveLine) {
    show(R.id.heimdall_side_icon, line.icon != null)
    if (line.icon != null) setIcon(scene, R.id.heimdall_side_icon, line.icon, line.color)
}

internal fun RemoteViews.setSideWord(scene: Scene, line: SaveLine, isShown: Boolean) {
    setTextOrHide(R.id.heimdall_side, line.word.takeIf { isShown })
    paintText(scene, R.id.heimdall_side, line.color)
}
