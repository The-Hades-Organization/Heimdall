package dev.hades.heimdall.bridge

import android.widget.RemoteViews

/** Every save of every game, on a neutral surface. Only the button takes the color. */
class GamesWidget : HeimdallWidget() {
    override fun variants(scene: Scene, id: Int): List<Variant> = listOf(
        Variant(180, 110) { if (scene.saves.isEmpty()) scene.plain() else list(scene, it) },
    )

    private fun list(scene: Scene, height: Int): RemoteViews {
        val views = scene.views(R.layout.heimdall_list)
        val moment = scene.compared
        val seen = when {
            scene.copy != null || scene.isAllSame || moment == null -> scene.seen
            else -> "${scene.counterpart}, $moment".replaceFirstChar { it.uppercaseChar() }
        }
        views.setHeader(scene, Look.QUIET, scene.short, seen)
        views.show(R.id.heimdall_columns, false)
        val rows = scene.lines().map { row(scene, it) }
        val rowHeight = 2 + maxOf(48, 8 + scene.scaled(40))
        views.setRows(scene, rows, (height - LIST_HEADER_DP) / rowHeight)
        return views
    }

    private fun row(scene: Scene, line: SaveLine): RemoteViews {
        val row = scene.views(R.layout.heimdall_row_fact)
        row.setSave(scene, line)
        row.setTextOrHide(R.id.heimdall_fact, line.fact)
        row.setSideIcon(scene, line)
        return row
    }
}
