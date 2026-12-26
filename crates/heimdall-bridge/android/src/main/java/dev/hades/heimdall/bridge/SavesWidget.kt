package dev.hades.heimdall.bridge

import android.view.View
import android.widget.RemoteViews
import androidx.annotation.ColorRes
import androidx.annotation.DrawableRes

/** Both phones side by side, this one always on the left, each save where it is ahead. */
class SavesWidget : HeimdallWidget() {
    private enum class Side(val tile: Int, val icon: Int, val label: Int, val detail: Int) {
        LEFT(
            R.id.heimdall_left,
            R.id.heimdall_left_icon,
            R.id.heimdall_left_name,
            R.id.heimdall_left_detail,
        ),
        RIGHT(
            R.id.heimdall_right,
            R.id.heimdall_right_icon,
            R.id.heimdall_right_name,
            R.id.heimdall_right_detail,
        ),
    }

    private class Tile(
        val kind: TileKind,
        val name: String?,
        val detail: String?,
        val packageName: String? = null,
    )

    override fun variants(scene: Scene, id: Int): List<Variant> {
        if (scene.saves.isEmpty()) {
            return listOf(
                Variant(130, 40) { scene.tiny(scene.look.surface, scene.look.content) },
                Variant(180, 110) { scene.plain() },
            )
        }
        return listOf(
            Variant(180, 40) { strip(scene) },
            Variant(180, 130) { bridge(scene) },
            Variant(180, 240) { list(scene, it) },
        )
    }

    private fun RemoteViews.setTile(scene: Scene, side: Side, tile: Tile, hasIcon: Boolean = true) {
        setShape(side.tile, tile.kind.shape)
        val isIconShown = hasIcon && !scene.isLarge && tile.packageName != null
        show(side.icon, isIconShown)
        if (isIconShown) setGameIcon(scene, side.icon, tile.packageName.orEmpty())
        setTextOrHide(side.label, tile.name)
        setTextOrHide(side.detail, tile.detail)
        paintText(scene, side.label, tile.kind.content)
        paintText(scene, side.detail, tile.kind.content)
    }

    /** What each phone has to give. A question comes first, with its save on both sides. */
    private fun sides(scene: Scene): Pair<Tile, Tile>? {
        val lines = scene.lines()
        val question = lines.find { it.save.side == GlanceSide.QUESTION }
        if (question != null && scene.copy == null) {
            val save = question.save
            val icon = question.game.packageName
            return Tile(TileKind.QUESTION, save.name, save.here, icon) to
                Tile(TileKind.QUESTION, save.name, save.there, icon)
        }
        val here = lines.filter { it.save.side == GlanceSide.HERE }
        val there = lines.filter { it.save.side == GlanceSide.THERE }
        if (here.isEmpty() && there.isEmpty()) return null
        return tile(scene, here) { it.here } to tile(scene, there) { it.there }
    }

    private fun tile(
        scene: Scene,
        lines: List<SaveLine>,
        progress: (GlanceSave) -> String?,
    ): Tile {
        val line = lines.find { it.save.id == scene.copy?.saveId }
            ?: lines.firstOrNull()
            ?: return Tile(TileKind.BEHIND, null, scene.uncompared ?: "Nada novo")
        val detail = when {
            scene.copy != null -> line.word
            lines.size > 1 -> "e mais ${lines.size - 1}"
            else -> progress(line.save)
        }
        return Tile(TileKind.ahead(scene), line.save.name, detail, line.game.packageName)
    }

    private fun strip(scene: Scene): RemoteViews {
        val views = scene.views(R.layout.heimdall_saves_strip)
        val sides = sides(scene)
        val time = scene.seenShort.orEmpty()
        if (sides == null) {
            val text = when {
                scene.isAllSame -> "Com o ${scene.counterpart}"
                scene.isLarge && scene.copy == null -> scene.seenShort
                else -> seen(scene)
            }
            views.setTile(scene, Side.LEFT, Tile(TileKind.PLAIN, scene.short, text))
        } else {
            // Large letters may cut the name, never the time.
            val about =
                if (scene.isLarge) "$time, ${scene.counterpart}" else "${scene.counterpart}, $time"
            val there = about.replaceFirstChar { it.uppercaseChar() }
            val (left, right) = sides
            views.setTile(scene, Side.LEFT, Tile(left.kind, left.name ?: left.detail, "Aqui"))
            views.setTile(scene, Side.RIGHT, Tile(right.kind, right.name ?: right.detail, there))
        }
        views.show(R.id.heimdall_right, sides != null)
        views.setBridge(scene)
        views.openAppOnTap(scene)
        views.setContentDescription(R.id.heimdall_left, spokenSide(scene, GlanceSide.HERE))
        views.setContentDescription(R.id.heimdall_right, spokenSide(scene, GlanceSide.THERE))
        return views
    }

    /** The time, then the saves that the title may leave out. */
    private fun seen(scene: Scene): String? {
        val uncompared = scene.uncompared.takeIf { scene.title != scene.spokenUncompared }
        return listOfNotNull(scene.seen, uncompared).joinToString().ifEmpty { null }
    }

    private fun spokenSide(scene: Scene, side: GlanceSide): String {
        val compared = spokenCompared(scene, side)
        return listOfNotNull(compared, scene.spokenUncompared).joinToString(". ")
    }

    /** Null when there is nothing to say but that some saves were not compared. */
    private fun spokenCompared(scene: Scene, side: GlanceSide): String? {
        val lines = scene.lines()
        val shown = lines.filter { it.save.side == side || it.save.side == GlanceSide.QUESTION }
        if (shown.isNotEmpty()) return shown.joinToString(" ") { it.spoken }.removeSuffix(".")
        val hasSides = lines.any {
            it.save.side == GlanceSide.HERE || it.save.side == GlanceSide.THERE
        }
        if (!hasSides) return listOfNotNull(scene.title, scene.seen).joinToString(". ")
        return when {
            scene.uncompared != null -> null
            side == GlanceSide.HERE -> "Nada novo neste celular"
            else -> "Nada novo no ${scene.counterpart}"
        }
    }

    /** The button between the phones, or the copy under way in its place. */
    private fun RemoteViews.setBridge(scene: Scene) {
        val label = scene.verb.takeUnless { scene.isLarge || it.orEmpty().length > 12 }
        setButton(scene, label)
        show(R.id.heimdall_copying, scene.copy != null)
        setTextOrHide(R.id.heimdall_position, scene.copy?.let { it.position ?: it.verb })
        setCopyBar(scene.copy)
    }

    private fun RemoteViews.setPhones(scene: Scene) {
        setTextViewText(R.id.heimdall_here_phone, phoneName(scene.context))
        show(R.id.heimdall_here_about, !scene.isLarge)
        setTextViewText(R.id.heimdall_there_phone, scene.counterpartLabel())
        val about = if (scene.copy != null) "conectado" else scene.compared?.let { "visto $it" }
        setTextOrHide(R.id.heimdall_there_about, about.takeIf { !scene.isLarge })
        openAppOnTap(scene)
    }

    private fun bridge(scene: Scene): RemoteViews {
        val views = scene.views(R.layout.heimdall_saves)
        views.setPhones(scene)
        val sides = sides(scene)
        views.show(R.id.heimdall_sides, sides != null)
        views.show(R.id.heimdall_summary, sides == null)
        if (sides == null) {
            val saves = Scene.savesText(scene.saves.size)
            views.setTextViewText(
                R.id.heimdall_summary_name,
                if (scene.isAllSame) "$saves, igual nos dois" else scene.title,
            )
            views.setTextOrHide(
                R.id.heimdall_summary_detail,
                if (scene.isAllSame) scene.compared?.let { "Visto $it" } else seen(scene),
            )
            views.setIcon(
                scene,
                R.id.heimdall_summary_icon,
                scene.icon,
                R.color.heimdall_on_surface,
            )
        } else {
            views.setTile(scene, Side.LEFT, sides.first)
            views.setTile(scene, Side.RIGHT, sides.second)
        }
        views.setContentDescription(R.id.heimdall_left, spokenSide(scene, GlanceSide.HERE))
        views.setContentDescription(R.id.heimdall_right, spokenSide(scene, GlanceSide.THERE))
        views.setBridge(scene)

        views.show(R.id.heimdall_wide, sides == null && scene.action != null)
        views.setShape(R.id.heimdall_wide, scene.look.button)
        views.setIcon(scene, R.id.heimdall_wide_icon, scene.buttonIcon, scene.look.onButton)
        views.setTextViewText(R.id.heimdall_wide_text, scene.verb)
        views.paintText(scene, R.id.heimdall_wide_text, scene.look.onButton)
        views.setContentDescription(R.id.heimdall_wide, scene.action)
        views.setOnClickPendingIntent(R.id.heimdall_wide, ShortcutActivity.press(scene.context))

        val same = scene.lines().filter { it.save.side == GlanceSide.SAME }
        // With something on both sides, neither of them has room to tell it.
        val isFull = sides != null && sides.first.name != null && sides.second.name != null
        val uncompared = scene.uncompared.takeIf { isFull }
        when {
            sides == null || scene.isLarge -> views.show(R.id.heimdall_across, false)
            uncompared != null -> views.setAcross(uncompared)
            same.isNotEmpty() -> views.setSame(scene, same)
            else -> views.show(R.id.heimdall_across, false)
        }
        return views
    }

    private fun RemoteViews.setAcross(text: String) {
        show(R.id.heimdall_across, true)
        show(R.id.heimdall_across_icon, false)
        show(R.id.heimdall_across_check, false)
        show(R.id.heimdall_across_word, false)
        setTextViewText(R.id.heimdall_across_name, text)
    }

    /** The saves that are the same go from one phone to the other. */
    private fun RemoteViews.setSame(scene: Scene, lines: List<SaveLine>) {
        val only = lines.singleOrNull()
        show(R.id.heimdall_across, true)
        show(R.id.heimdall_across_icon, only != null)
        show(R.id.heimdall_across_check, true)
        show(R.id.heimdall_across_word, true)
        if (only != null) setGameIcon(scene, R.id.heimdall_across_icon, only.game.packageName)
        setTextViewText(R.id.heimdall_across_name, only?.save?.name ?: Scene.savesText(lines.size))
        val word = if (only != null) "Igual" else "Iguais"
        // Out of reach, or in a copy begun by the other phone, the word would sound like now.
        val isOld = scene.isStale || scene.isAllSame || scene.copy != null
        setTextViewText(
            R.id.heimdall_across_word,
            if (isOld) listOfNotNull(word, scene.compared).joinToString(" ") else word,
        )
    }

    private fun list(scene: Scene, height: Int): RemoteViews {
        val views = scene.views(R.layout.heimdall_saves_list)
        views.setPhones(scene)
        val rows = scene.lines().map { lane(scene, it) }
        val lane = 4 + maxOf(48, scene.scaled(38))
        val taken = 28 + scene.scaled(if (scene.isLarge) 18 else 36) + 52
        views.setRows(scene, rows, (height - taken) / lane)
        views.setBridge(scene)
        return views
    }

    private fun lane(scene: Scene, line: SaveLine): RemoteViews {
        val row = scene.views(R.layout.heimdall_row_lane)
        val save = line.save
        row.setContentDescription(R.id.heimdall_row, line.spoken)
        val isSame = save.side == GlanceSide.SAME
        row.show(R.id.heimdall_sides, !isSame)
        if (isSame) {
            row.setSame(scene, listOf(line))
            return row
        }
        row.show(R.id.heimdall_across, false)
        val icon = line.game.packageName
        val ahead = TileKind.ahead(scene)
        val detail = line.word.takeIf { scene.copy != null && it.isNotEmpty() }
        val (left, right) = when (save.side) {
            GlanceSide.HERE ->
                Tile(ahead, save.name, detail ?: save.here, icon) to
                    Tile(TileKind.BEHIND, null, save.there)
            GlanceSide.THERE ->
                Tile(TileKind.BEHIND, null, save.here) to
                    Tile(ahead, save.name, detail ?: save.there, icon)
            GlanceSide.QUESTION ->
                Tile(TileKind.QUESTION, save.name, save.here, icon) to
                    Tile(TileKind.QUESTION, save.name, save.there, icon)
            else ->
                Tile(TileKind.OLD, save.name, save.here, icon) to
                    Tile(TileKind.BEHIND, null, save.there ?: "Sem comparação")
        }
        row.setTile(scene, Side.LEFT, left)
        row.setTile(scene, Side.RIGHT, right)
        row.setDirection(scene, save.side)
        return row
    }
}

/** How a save looks on one of the phones. */
internal enum class TileKind(@DrawableRes val shape: Int, @ColorRes val content: Int) {
    AHEAD(R.drawable.heimdall_tile_ahead, R.color.heimdall_on_primary_container),
    QUESTION(R.drawable.heimdall_tile_question, R.color.heimdall_on_tertiary_container),
    PLAIN(R.drawable.heimdall_tile_plain, R.color.heimdall_on_surface),

    /** What was known before the other phone went out of reach. */
    OLD(R.drawable.heimdall_tile_old, R.color.heimdall_on_surface),
    BEHIND(R.drawable.heimdall_tile_behind, R.color.heimdall_on_surface_variant),
    ;

    companion object {
        fun ahead(scene: Scene): TileKind = if (scene.isStale) OLD else AHEAD
    }
}

/** The arrow points to the phone that receives the save. */
internal fun RemoteViews.setDirection(scene: Scene, side: GlanceSide) {
    val icon = when (side) {
        GlanceSide.HERE -> R.drawable.heimdall_arrow_right
        GlanceSide.THERE -> R.drawable.heimdall_arrow_left
        else -> R.drawable.heimdall_choose
    }
    val look = when {
        side == GlanceSide.QUESTION -> Look.ATTENTION
        scene.isStale -> Look.QUIET
        else -> Look.ACTION
    }
    val isShown = side != GlanceSide.UNKNOWN && side != GlanceSide.SAME
    // Not gone: the space keeps both sides under their phones.
    setViewVisibility(R.id.heimdall_direction, if (isShown) View.VISIBLE else View.INVISIBLE)
    setShape(R.id.heimdall_direction, look.button)
    setIcon(scene, R.id.heimdall_arrow, icon, look.onButton)
}
