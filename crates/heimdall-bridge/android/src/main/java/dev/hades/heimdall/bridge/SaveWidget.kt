package dev.hades.heimdall.bridge

import android.widget.RemoteViews

/** One save on both phones. */
class SaveWidget : HeimdallWidget() {
    override fun variants(scene: Scene, id: Int): List<Variant> {
        val choice = Memory(scene.context).choice(id)
        val line = scene.lines().find { it.save.id == choice?.id }
        return listOf(
            Variant(110, 110) {
                when {
                    line != null -> compare(scene, line)
                    choice == null -> ask(scene, id, "Escolher o save", "Toque para escolher")
                    scene.saves.isEmpty() -> wait(scene, choice)
                    else -> ask(
                        scene,
                        id,
                        "${choice.name} saiu da lista",
                        "Toque para escolher outro",
                    )
                }
            },
        )
    }

    private fun compare(scene: Scene, line: SaveLine): RemoteViews {
        val views = scene.views(R.layout.heimdall_save)
        val save = line.save
        val isSame = save.side == GlanceSide.SAME
        views.setPhones(scene, isShown = true)
        views.show(R.id.heimdall_sides, !isSame)
        views.show(R.id.heimdall_across, isSame)
        views.show(R.id.heimdall_across_check, true)
        views.setTextViewText(R.id.heimdall_across_name, "Igual")

        val ahead = TileKind.ahead(scene)
        val (left, right) = when (save.side) {
            GlanceSide.HERE -> ahead to TileKind.BEHIND
            GlanceSide.THERE -> TileKind.BEHIND to ahead
            GlanceSide.QUESTION -> TileKind.QUESTION to TileKind.QUESTION
            else -> TileKind.OLD to TileKind.BEHIND
        }
        views.setShape(R.id.heimdall_left, left.shape)
        views.setShape(R.id.heimdall_right, right.shape)
        views.setTextViewText(R.id.heimdall_left_name, save.here ?: UNKNOWN_PROGRESS)
        views.setTextViewText(R.id.heimdall_right_name, save.there ?: UNKNOWN_PROGRESS)
        views.paintText(scene, R.id.heimdall_left_name, left.content)
        views.paintText(scene, R.id.heimdall_right_name, right.content)
        views.setDirection(scene, save.side)

        val copy = scene.copy?.takeIf { it.saveId == save.id }
        views.show(R.id.heimdall_game_icon, !scene.isLarge)
        views.setGameIcon(scene, R.id.heimdall_game_icon, line.game.packageName)
        views.setTextViewText(R.id.heimdall_name, save.name)
        views.setTextOrHide(R.id.heimdall_fact, fact(scene, line).takeIf { !scene.isLarge })
        views.setCopyBar(copy)
        views.setContentDescription(R.id.heimdall_widget, line.spoken)
        views.openAppOnTap(scene)
        return views
    }

    private fun fact(scene: Scene, line: SaveLine): String? = when {
        // Nothing is due for a save that is the same, and its comparison has a time.
        scene.copy != null && line.save.side != GlanceSide.SAME -> line.word
        line.save.side == GlanceSide.QUESTION -> "Escolher no app"
        scene.isUnpaired -> "Sem outro celular"
        line.save.side == GlanceSide.UNKNOWN -> "Sem comparação"
        else -> scene.compared?.let { "Visto $it" }
    }

    private fun RemoteViews.setPhones(scene: Scene, isShown: Boolean) {
        show(R.id.heimdall_here_phone, isShown)
        show(R.id.heimdall_there_phone, isShown)
        setTextViewText(R.id.heimdall_there_phone, scene.counterpartLabel())
    }

    /** The list is not here yet, as after an update of the app. */
    private fun wait(scene: Scene, choice: Choice): RemoteViews {
        val views = message(scene, scene.short, choice.name, "Abra o app para comparar")
        views.openAppOnTap(scene)
        return views
    }

    private fun ask(scene: Scene, id: Int, title: String, hint: String): RemoteViews {
        val views = message(scene, title, hint, null)
        views.setOnClickPendingIntent(
            R.id.heimdall_widget,
            ChoiceActivity.open(scene.context, id),
        )
        return views
    }

    private fun message(scene: Scene, text: String, name: String, fact: String?): RemoteViews {
        val views = scene.views(R.layout.heimdall_save)
        views.setPhones(scene, isShown = false)
        views.show(R.id.heimdall_sides, false)
        views.show(R.id.heimdall_direction, false)
        views.show(R.id.heimdall_across, true)
        views.show(R.id.heimdall_across_check, false)
        views.setTextViewText(R.id.heimdall_across_name, text)
        views.show(R.id.heimdall_game_icon, false)
        views.setTextViewText(R.id.heimdall_name, name)
        views.setTextOrHide(R.id.heimdall_fact, fact)
        views.setCopyBar(null)
        views.setContentDescription(
            R.id.heimdall_widget,
            listOfNotNull(text, name, fact).joinToString(". "),
        )
        return views
    }

    private companion object {
        const val UNKNOWN_PROGRESS = "?"
    }
}
