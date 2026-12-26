package dev.hades.heimdall.bridge

import android.widget.RemoteViews

private const val ROW_GAME_DP = 32
private const val MOST_GAMES = 4

/**
 * One drawing for each size, from "is there something to do?" to both sides of each
 * save. The name of the class stays: widgets placed by version 1.0 point to it.
 */
class SyncWidget : HeimdallWidget() {
    override fun variants(scene: Scene, id: Int): List<Variant> {
        val variants = arrayListOf(
            Variant(40, 40) {
                scene.tiny(scene.look.surface, scene.look.content)
            },
            Variant(130, 40) { strip(scene) },
        )
        // Text above, button below: what is left is for the games.
        val base = 84 + scene.scaled(40)
        val row = maxOf(ROW_GAME_DP, scene.scaled(24))
        val games = if (scene.isLarge) 0 else minOf(scene.games.size, MOST_GAMES)
        for (count in 0..games) {
            variants.add(Variant(130, base + count * row) { tall(scene, count) })
        }
        if (scene.saves.isEmpty()) {
            variants.add(Variant(260, base) { scene.plain() })
        } else {
            variants.add(Variant(260, 130) { list(scene, isCompared = false, height = it) })
            variants.add(Variant(260, 240) { list(scene, isCompared = true, height = it) })
        }
        return variants
    }

    private fun strip(scene: Scene): RemoteViews {
        val views = scene.views(R.layout.heimdall_strip)
        val look = scene.look
        views.setShape(R.id.heimdall_widget, look.surface)
        views.setShape(R.id.heimdall_icon, look.button)
        views.setIcon(scene, R.id.heimdall_icon, scene.icon, look.onButton)
        views.show(R.id.heimdall_icon, !scene.isLarge)
        views.setSentence(scene, look, if (scene.isLarge) scene.word else scene.short, scene.seen)
        views.pressOnTap(scene)
        return views
    }

    private fun tall(scene: Scene, count: Int): RemoteViews {
        val views = scene.views(R.layout.heimdall_tall)
        views.setShape(R.id.heimdall_widget, scene.look.surface)
        views.setSentence(scene, scene.look, scene.short, scene.seen)
        views.setFewRows(scene, scene.games.map { gameRow(scene, it) }, count, "jogos")
        views.setButton(scene, scene.verb.takeUnless { scene.isLarge })
        views.openAppOnTap(scene)
        return views
    }

    private fun gameRow(scene: Scene, game: GlanceGame): RemoteViews {
        val row = scene.views(R.layout.heimdall_row_game)
        val text = summary(scene, game)
        row.setGameIcon(scene, R.id.heimdall_game_icon, game.packageName)
        row.setTextViewText(R.id.heimdall_name, text)
        row.paintText(scene, R.id.heimdall_name, scene.look.content)
        row.setContentDescription(R.id.heimdall_row, "${game.name}: $text")
        return row
    }

    private fun summary(scene: Scene, game: GlanceGame): String {
        val moving = game.saves.any { it.id == scene.copy?.saveId }
        if (moving) return scene.copy?.verb.orEmpty()
        fun count(side: GlanceSide) = game.saves.count { it.side == side }
        val questions = count(GlanceSide.QUESTION)
        val there = count(GlanceSide.THERE)
        val here = count(GlanceSide.HERE)
        return when {
            questions > 0 -> "Escolher $questions"
            // What was copied already still counts here, so a copy tells no numbers.
            scene.copy != null || count(GlanceSide.UNKNOWN) > 0 && there + here == 0 ->
                Scene.savesText(game.saves.size)
            there > 0 && here > 0 -> "Receber $there, enviar $here"
            there > 0 -> "Receber $there"
            here > 0 -> "Enviar $here"
            else -> "Igual"
        }
    }

    private fun list(scene: Scene, isCompared: Boolean, height: Int): RemoteViews {
        val views = scene.views(R.layout.heimdall_list)
        views.setHeader(scene, scene.look, scene.title, scene.seen)
        val hasSides = scene.saves.any { it.side != GlanceSide.SAME && it.there != null }
        val hasColumns = isCompared && hasSides && !scene.isLarge
        views.show(R.id.heimdall_columns, hasColumns)
        views.setTextViewText(R.id.heimdall_column_there, scene.counterpart)
        views.paintText(scene, R.id.heimdall_column_here, scene.look.content)
        views.paintText(scene, R.id.heimdall_column_there, scene.look.content)
        val rows = scene.lines().map {
            if (isCompared) compareRow(scene, it) else saveRow(scene, it)
        }
        val rowHeight = 2 + maxOf(48, 8 + scene.scaled(if (isCompared) 40 else 22))
        val taken = LIST_HEADER_DP + if (hasColumns) 20 else 0
        views.setRows(scene, rows, (height - taken) / rowHeight)
        return views
    }

    private fun saveRow(scene: Scene, line: SaveLine): RemoteViews {
        val row = scene.views(R.layout.heimdall_row_save)
        row.setSave(scene, line)
        row.setSideIcon(scene, line)
        row.setSideWord(scene, line, isShown = !scene.isLarge)
        return row
    }

    private fun compareRow(scene: Scene, line: SaveLine): RemoteViews {
        val row = scene.views(R.layout.heimdall_row_compare)
        val save = line.save
        row.setSave(scene, line)
        row.setSideWord(scene, line, isShown = true)
        val isSame = save.side == GlanceSide.SAME
        val here = if (isSame) save.here?.let { "$it nos dois" } ?: "Igual nos dois" else save.here
        val hasBoth = !isSame && save.there != null
        row.setTextViewText(R.id.heimdall_here, here ?: "Não está aqui".takeIf { hasBoth })
        row.show(R.id.heimdall_there, hasBoth)
        row.setTextViewText(R.id.heimdall_there, save.there)
        val arrow = when (save.side) {
            GlanceSide.HERE -> R.drawable.heimdall_arrow_right
            GlanceSide.THERE -> R.drawable.heimdall_arrow_left
            GlanceSide.QUESTION -> R.drawable.heimdall_choose
            else -> null
        }
        row.show(R.id.heimdall_arrow, hasBoth && arrow != null)
        if (arrow != null) {
            row.setIcon(scene, R.id.heimdall_arrow, arrow, R.color.heimdall_on_surface_variant)
        }
        val ahead = R.color.heimdall_on_surface
        val behind = R.color.heimdall_on_surface_variant
        val isHereBehind = save.side == GlanceSide.THERE || isSame
        val isThereBehind = save.side == GlanceSide.HERE
        row.paintText(scene, R.id.heimdall_here, if (isHereBehind) behind else ahead)
        row.paintText(scene, R.id.heimdall_there, if (isThereBehind) behind else ahead)
        return row
    }
}
