package dev.hades.heimdall.bridge

import android.widget.RemoteViews

/** Whether something has to arrive before the person opens one game. */
class GameWidget : HeimdallWidget() {
    private class Content(
        val look: Look,
        val title: String,
        val name: String?,
        val fact: String?,
        /** The moment in [title] or [fact], alone. Large letters have no room for more. */
        val time: String? = null,
        val packageName: String?,
        val copy: CopyGlance? = null,
        /** There is no game to follow: the tap opens the choice. */
        val asksChoice: Boolean = false,
        val spokenGame: String? = null,
    )

    override fun variants(scene: Scene, id: Int): List<Variant> {
        val content = content(scene, id)
        return listOf(
            // The icon of the game itself is likely to be beside this one.
            Variant(110, 40) { draw(scene, id, content, R.layout.heimdall_game, false) },
            Variant(250, 40) {
                draw(scene, id, content, R.layout.heimdall_game, !scene.isLarge)
            },
            Variant(110, 130) { draw(scene, id, content, R.layout.heimdall_game_square, true) },
        )
    }

    private fun content(scene: Scene, id: Int): Content {
        val choice = Memory(scene.context).choice(id)
            ?: return Content(
                Look.QUIET,
                "Escolher o jogo",
                "Toque para escolher",
                null,
                packageName = null,
                asksChoice = true,
            )
        val game = scene.games.find { it.id == choice.id }
        if (game != null) return ofGame(scene, game)
        val installed = InstalledGames.names(scene.context).find { it.first == choice.id }
        if (installed == null) {
            return Content(
                Look.QUIET,
                "${choice.name} saiu daqui",
                "Toque para escolher outro",
                null,
                packageName = null,
                asksChoice = true,
            )
        }
        val hasList = scene.saves.isNotEmpty()
        return Content(
            Look.QUIET,
            if (hasList) "Nenhum save" else scene.short,
            choice.name,
            if (hasList) scene.compared else scene.seen,
            scene.seenShort.takeIf { hasList && scene.compared != null },
            installed.second,
            spokenGame = choice.name,
        )
    }

    private fun ofGame(scene: Scene, game: GlanceGame): Content {
        fun first(side: GlanceSide) = game.saves.filter { it.side == side }
        val moment = scene.compared
        val time = scene.seenShort.takeIf { moment != null }
        fun content(
            look: Look,
            title: String,
            name: String?,
            fact: String?,
            time: String? = null,
        ) = Content(look, title, name, fact, time, game.packageName, spokenGame = game.name)

        val moving = game.saves.find { it.id == scene.copy?.saveId }
        if (scene.copy != null && moving != null) {
            return Content(
                Look.ACTION,
                scene.copy.verb,
                moving.name,
                null,
                packageName = game.packageName,
                copy = scene.copy,
                spokenGame = game.name,
            )
        }
        val questions = first(GlanceSide.QUESTION)
        val there = first(GlanceSide.THERE)
        val here = first(GlanceSide.HERE)
        val unknown = first(GlanceSide.UNKNOWN)
        val pending = there.ifEmpty { here }
        return when {
            questions.isNotEmpty() ->
                content(
                    Look.ATTENTION,
                    "Escolher versão",
                    names(questions),
                    moment?.let { "Visto $it" },
                    time,
                )
            // The ones already copied still count until the copy ends.
            scene.copy != null && pending.isNotEmpty() ->
                content(Look.QUIET, scene.copy.title, names(pending), "Espere para abrir o jogo")
            pending.isNotEmpty() && scene.isStale -> {
                val verb = if (there.isEmpty()) "enviar" else "receber"
                val fact = joined("Faltava $verb", moment)
                content(Look.QUIET, scene.short, names(pending), fact, time)
            }
            // Behind here, playing now is a mistake. Ahead, the copy can wait.
            there.isNotEmpty() -> {
                val fact = there.first().there?.let { "$it no ${scene.counterpart}" }
                content(Look.ACTION, "Falta receber", names(there), joined(fact, moment), time)
            }
            here.isNotEmpty() -> {
                val fact = here.first().here?.let { "$it aqui" }
                content(Look.QUIET, "Falta enviar", names(here), joined(fact, moment), time)
            }
            unknown.isNotEmpty() ->
                content(
                    Look.QUIET,
                    if (scene.isUnpaired) "Sem outro celular" else "Falta comparar",
                    names(unknown),
                    unknown.first().here?.let { "$it aqui" },
                )
            else -> {
                val fact = "Mesma versão no ${scene.counterpart}"
                val same = names(game.saves)
                // One line of large letters may cut the time, so it goes below.
                if (scene.isLarge) {
                    content(Look.QUIET, "Igual", same, joined(fact, moment), time)
                } else {
                    content(Look.QUIET, "Igual ${moment.orEmpty()}".trim(), same, fact)
                }
            }
        }
    }

    private fun joined(fact: String?, moment: String?): String =
        listOfNotNull(fact, moment).joinToString()

    private fun names(saves: List<GlanceSave>): String = when (saves.size) {
        1 -> saves[0].name
        2 -> "${saves[0].name} e ${saves[1].name}"
        else -> "${saves[0].name} e mais ${saves.size - 1}"
    }

    private fun draw(
        scene: Scene,
        id: Int,
        content: Content,
        layout: Int,
        hasIcon: Boolean,
    ): RemoteViews {
        val views = scene.views(layout)
        val look = content.look
        views.setShape(R.id.heimdall_widget, look.surface)
        views.show(R.id.heimdall_game_icon, hasIcon && content.packageName != null)
        if (content.packageName != null) {
            views.setGameIcon(scene, R.id.heimdall_game_icon, content.packageName)
        }
        views.setTextViewText(R.id.heimdall_title, content.title)
        val hasName = !scene.isLarge || content.asksChoice
        views.setTextOrHide(R.id.heimdall_name, content.name.takeIf { hasName })
        views.setTextOrHide(R.id.heimdall_fact, if (scene.isLarge) content.time else content.fact)
        for (text in listOf(R.id.heimdall_title, R.id.heimdall_name, R.id.heimdall_fact)) {
            views.paintText(scene, text, look.content)
        }
        views.setCopyBar(content.copy)
        val hasButton = scene.action != null && !content.asksChoice
        views.show(R.id.heimdall_button, hasButton)
        views.setShape(R.id.heimdall_button, look.button)
        views.setIcon(scene, R.id.heimdall_button_icon, scene.buttonIcon, look.onButton)
        views.setContentDescription(R.id.heimdall_button, scene.action)
        views.setOnClickPendingIntent(R.id.heimdall_button, ShortcutActivity.press(scene.context))
        views.setContentDescription(
            R.id.heimdall_widget,
            listOfNotNull(content.spokenGame, content.title, content.name, content.fact)
                .joinToString(". "),
        )
        if (content.asksChoice) {
            views.setOnClickPendingIntent(
                R.id.heimdall_widget,
                ChoiceActivity.open(scene.context, id),
            )
        } else {
            views.openAppOnTap(scene)
        }
        return views
    }
}
