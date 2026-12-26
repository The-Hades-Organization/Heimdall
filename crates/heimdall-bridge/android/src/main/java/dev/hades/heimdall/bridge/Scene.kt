package dev.hades.heimdall.bridge

import android.content.Context
import android.text.format.DateFormat
import androidx.annotation.ColorRes
import androidx.annotation.DrawableRes
import java.text.SimpleDateFormat
import java.time.Instant
import java.time.LocalDate
import java.time.ZoneId
import java.util.Date
import java.util.Locale

/** `ALL_SAME` in `outlook.rs`. A closed app cannot say it without the time. */
private const val ALL_SAME = "Tudo igual"

/** The same roles as the panel of the app. */
internal enum class Look(
    @DrawableRes val surface: Int,
    @ColorRes val content: Int,
    @DrawableRes val button: Int,
    @ColorRes val onButton: Int,
) {
    QUIET(
        R.drawable.heimdall_surface_quiet,
        R.color.heimdall_on_surface,
        R.drawable.heimdall_pill_quiet,
        R.color.heimdall_on_secondary_container,
    ),
    ACTION(
        R.drawable.heimdall_surface_action,
        R.color.heimdall_on_primary_container,
        R.drawable.heimdall_pill_action,
        R.color.heimdall_on_primary,
    ),
    ATTENTION(
        R.drawable.heimdall_surface_attention,
        R.color.heimdall_on_tertiary_container,
        R.drawable.heimdall_pill_attention,
        R.color.heimdall_on_tertiary,
    ),
    FAILURE(
        R.drawable.heimdall_surface_failure,
        R.color.heimdall_on_error_container,
        R.drawable.heimdall_pill_failure,
        R.color.heimdall_on_error,
    ),
    ;

    companion object {
        fun of(tone: GlanceTone): Look = when (tone) {
            GlanceTone.QUIET -> QUIET
            GlanceTone.ACTION -> ACTION
            GlanceTone.ATTENTION -> ATTENTION
            GlanceTone.FAILURE -> FAILURE
        }
    }
}

/** What every widget says at one moment. */
internal class Scene(val context: Context) {
    val copy: CopyGlance? = Surfaces.copy
    val glance: Glance? = Surfaces.copyGlance ?: Memory(context).glance
    val games: List<GlanceGame> =
        glance?.games.orEmpty().map { if (copy == null) it else it.during(copy) }
    val saves: List<GlanceSave> = games.flatMap { it.saves }
    val fontScale: Float = context.resources.configuration.fontScale

    /** With letters this big, a widget shows less instead of cutting the words. */
    val isLarge = fontScale >= 1.5f

    val tone: GlanceTone =
        if (copy != null) GlanceTone.ACTION else glance?.tone ?: GlanceTone.QUIET
    val look = Look.of(tone)

    private val claimsSame = copy == null && glance?.short == ALL_SAME
    val isAllSame = claimsSame && saves.all { it.side == GlanceSide.SAME }

    /** There is no other phone, so nothing is missing from the comparison. */
    val isUnpaired = glance?.isUnpaired == true

    private val unknownCount =
        if (isUnpaired) 0 else saves.count { it.side == GlanceSide.UNKNOWN }

    /** "2 sem comparação". Null when every save was compared. */
    val uncompared: String? = if (unknownCount > 0) "$unknownCount sem comparação" else null

    /** The same, on its own. */
    val spokenUncompared: String? =
        if (unknownCount > 0) "${savesText(unknownCount)} sem comparação" else null

    /** The sides are only what was seen last, and no copy follows from them now. */
    val isStale = copy == null && tone == GlanceTone.QUIET && !isAllSame

    val counterpart: String = glance?.counterpart ?: "outro celular"

    /** "às 21:35". Null while nothing was compared. */
    val compared: String? = glance?.comparedAt?.let { moment(it) }
    private val seenMoment: String? = compared ?: glance?.seenAt?.let { moment(it) }

    /** "21:35", or the day when it was not today. */
    val seenShort: String? = seenMoment?.let {
        it.removePrefix("às ").removePrefix("em ").substringBefore(',')
    }

    /** Above the side of the other phone. Large letters may cut the name, never the time. */
    fun counterpartLabel(): String {
        val time = seenShort.takeIf { isLarge && copy == null && compared != null }
        return listOfNotNull(time, counterpart).joinToString()
            .replaceFirstChar { it.uppercaseChar() }
    }

    val title: String = when {
        copy != null -> copy.title
        glance == null -> "Heimdall"
        isAllSame -> "Igual $seenMoment"
        claimsSame -> spokenUncompared ?: "Há saves sem comparação"
        else -> glance.title
    }

    /** The title in few words. */
    val short: String = when {
        copy != null -> copy.title
        glance == null -> "Abrir o Heimdall"
        isAllSame || claimsSame -> title
        else -> glance.short
    }

    val seen: String? = when {
        copy != null -> copy.position
        glance == null -> "Abra o app para ver os saves"
        isAllSame && glance.counterpart != null -> "Com o ${glance.counterpart}"
        isAllSame -> null
        else -> "Visto $seenMoment"
    }

    /** Label of the button; null when it would only open the app. */
    val action: String? = if (copy != null) null else glance?.action

    /** The action in one word. */
    val verb: String? = action?.let { if (it.startsWith("Tentar")) it else it.substringBefore(' ') }

    private val toCopy =
        saves.count { it.side == GlanceSide.HERE || it.side == GlanceSide.THERE }

    /** What fits in one cell. */
    val word: String = when {
        copy != null -> copy.position ?: "Copiando"
        isAllSame -> "Igual"
        tone == GlanceTone.ACTION && toCopy > 0 -> savesText(toCopy)
        else -> verb ?: "Abrir"
    }

    @DrawableRes
    val icon: Int = when {
        copy != null && copy.isReceiving -> R.drawable.heimdall_receive
        copy != null -> R.drawable.heimdall_send
        isAllSame -> R.drawable.heimdall_check
        action == null -> R.drawable.heimdall_mark
        else -> actionIcon()
    }

    @DrawableRes
    val buttonIcon: Int = actionIcon()

    /** For the screen reader. */
    val spoken: String =
        listOfNotNull(title, seen, action?.let { "Toque para $it" }).joinToString(". ")

    @DrawableRes
    private fun actionIcon(): Int = when {
        glance?.isQuestion == true -> R.drawable.heimdall_choose
        tone == GlanceTone.ACTION -> R.drawable.heimdall_sync
        else -> R.drawable.heimdall_refresh
    }

    /** Text sizes follow the font, and so does the room they need. */
    fun scaled(dp: Int): Int = (dp * fontScale).toInt()

    companion object {
        private val LOCALE: Locale = Locale.forLanguageTag("pt-BR")

        fun savesText(count: Int): String = if (count == 1) "1 save" else "$count saves"

        /** Android redraws each half hour, so the day may be late by that much. */
        private fun moment(milliseconds: Long): String {
            val zone = ZoneId.systemDefault()
            val day = Instant.ofEpochMilli(milliseconds).atZone(zone).toLocalDate()
            val today = LocalDate.now(zone)
            return when (day) {
                today -> "às ${format("HHmm", milliseconds)}"
                today.minusDays(1) -> "ontem, às ${format("HHmm", milliseconds)}"
                else -> "em ${format("dMMM", milliseconds)}"
            }
        }

        private fun format(fields: String, milliseconds: Long): String {
            val pattern = DateFormat.getBestDateTimePattern(LOCALE, fields)
            return SimpleDateFormat(pattern, LOCALE).format(Date(milliseconds))
        }
    }
}

/** What a widget says about one save. */
internal class SaveLine(private val scene: Scene, val game: GlanceGame, val save: GlanceSave) {
    private val isMoving = scene.copy != null && scene.copy.saveId == save.id
    private val isPending = save.side == GlanceSide.HERE || save.side == GlanceSide.THERE

    /** Empty when there is nothing sure to say. */
    val word: String = when {
        isMoving -> scene.copy?.verb.orEmpty()
        scene.copy != null && isPending -> if (scene.isWaiting(save)) "Na fila" else ""
        save.side == GlanceSide.HERE -> "Enviar"
        save.side == GlanceSide.THERE -> "Receber"
        save.side == GlanceSide.QUESTION -> "Escolher"
        save.side == GlanceSide.SAME -> "Igual"
        else -> ""
    }

    @DrawableRes
    val icon: Int? = when (save.side) {
        GlanceSide.HERE -> R.drawable.heimdall_send
        GlanceSide.THERE -> R.drawable.heimdall_receive
        GlanceSide.QUESTION -> R.drawable.heimdall_choose
        GlanceSide.SAME -> R.drawable.heimdall_check
        GlanceSide.UNKNOWN -> null
    }

    @ColorRes
    val color: Int = when {
        scene.isStale -> R.color.heimdall_on_surface_variant
        isPending -> R.color.heimdall_primary
        save.side == GlanceSide.QUESTION -> R.color.heimdall_tertiary
        else -> R.color.heimdall_on_surface_variant
    }

    /** "Receber, dia 14 no Pixel 8". */
    val fact: String = when (save.side) {
        GlanceSide.HERE -> joined(save.here?.let { "${inside(it)} aqui" })
        GlanceSide.THERE -> joined(save.there?.let { "${inside(it)} no ${scene.counterpart}" })
        GlanceSide.QUESTION -> if (isMoving) word else "Falta escolher"
        GlanceSide.SAME -> listOfNotNull("Igual", save.here?.let(::inside)).joinToString()
        GlanceSide.UNKNOWN -> save.here?.let { "${inside(it)} aqui" } ?: "Sem comparação"
    }

    val spoken: String = buildString {
        append("${save.name}, ${game.name}. ")
        append(if (isMoving) word else comparison())
        append(".")
        save.here?.let { append(" Aqui, $it.") }
        save.there?.let { append(" No ${scene.counterpart}, $it.") }
    }

    private fun comparison(): String {
        val side = when (save.side) {
            GlanceSide.HERE -> "Mais adiantado neste celular"
            GlanceSide.THERE -> "Mais adiantado no ${scene.counterpart}"
            GlanceSide.QUESTION -> "Falta escolher a versão no app"
            GlanceSide.SAME -> "Igual nos dois"
            GlanceSide.UNKNOWN -> return "Sem comparação"
        }
        return listOfNotNull(side, scene.compared?.let { "visto $it" }).joinToString()
    }

    private fun joined(progress: String?): String =
        listOfNotNull(word.ifEmpty { null }, progress).joinToString()

    /** In the middle of a sentence. */
    private fun inside(progress: String): String = progress.replaceFirstChar { it.lowercaseChar() }
}

private fun Scene.isWaiting(save: GlanceSave): Boolean = copy != null && Surfaces.isWaiting(save.id)

private fun GlanceGame.during(copy: CopyGlance): GlanceGame =
    GlanceGame(id, name, packageName, saves.map { it.during(copy) })

/** What was compared before says nothing of a save that this copy got to. */
private fun GlanceSave.during(copy: CopyGlance): GlanceSave {
    val now = when {
        id == copy.saveId -> copy.side
        side == GlanceSide.SAME && Surfaces.hasReached(id) -> GlanceSide.UNKNOWN
        else -> side
    }
    return if (now == side) this else GlanceSave(id, name, now, null, null)
}
