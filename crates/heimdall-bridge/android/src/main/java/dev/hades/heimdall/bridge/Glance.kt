package dev.hades.heimdall.bridge

import android.content.Context
import android.util.Log
import org.json.JSONArray
import org.json.JSONException
import org.json.JSONObject

internal enum class GlanceTone {
    QUIET,
    ACTION,
    ATTENTION,
    FAILURE,
    ;

    companion object {
        fun from(name: String): GlanceTone = when (name) {
            "action" -> ACTION
            "attention" -> ATTENTION
            "failure" -> FAILURE
            else -> QUIET
        }
    }
}

/** The phone where a save is ahead. */
internal enum class GlanceSide {
    /** Never compared, or the comparison no longer holds. */
    UNKNOWN,
    SAME,
    HERE,
    THERE,
    QUESTION,
    ;

    companion object {
        fun from(name: String): GlanceSide = when (name) {
            "same" -> SAME
            "here" -> HERE
            "there" -> THERE
            "question" -> QUESTION
            else -> UNKNOWN
        }
    }
}

/** `GlanceSave` in `heimdall-types`. */
internal class GlanceSave(
    val id: String,
    val name: String,
    val side: GlanceSide,
    val here: String?,
    val there: String?,
) {
    constructor(json: JSONObject) : this(
        json.getString("id"),
        json.getString("name"),
        GlanceSide.from(json.optString("side")),
        json.textOrNull("here"),
        json.textOrNull("there"),
    )
}

/** `GlanceGame` in `heimdall-types`. */
internal class GlanceGame(
    val id: String,
    val name: String,
    val packageName: String,
    val saves: List<GlanceSave>,
) {
    constructor(json: JSONObject) : this(
        json.getString("game"),
        json.getString("name"),
        json.getString("package"),
        json.optJSONArray("saves").readAll { GlanceSave(it) },
    )
}

/** `Glance` in `heimdall-types`: what the panel of the app says at rest. */
internal class Glance(private val json: JSONObject) {
    val tone = GlanceTone.from(json.getString("tone"))
    val title: String = json.getString("title")
    val support = json.textOrNull("support")
    val action = json.textOrNull("action")
    val short: String = json.getString("short")
    val isQuestion = json.getBoolean("isQuestion")

    /** Milliseconds since 1970. */
    val seenAt = json.getLong("seenAt")

    /** Age of the sides in [games]. Null while the phones were never compared. */
    val comparedAt: Long? = json.optLong("comparedAt").takeIf { it > 0 }
    val counterpart = json.textOrNull("counterpart")

    /** Version 1.0 stored nothing about the other phone, which is not the same as having none. */
    val isUnpaired = json.has("counterpart") && counterpart == null

    /** To tell whether the list is another one. */
    val listText: String = json.optJSONArray("games")?.toString().orEmpty()

    /** Empty in what version 1.0 stored. What asks for an action comes first. */
    val games: List<GlanceGame> =
        json.optJSONArray("games").readAll { GlanceGame(it) }.filter { it.saves.isNotEmpty() }

    override fun toString(): String = json.toString()
}

/** `CopyGlance` in `heimdall-types`: a copy under way. */
internal class CopyGlance(json: JSONObject) {
    val title: String = json.getString("title")
    val position = json.textOrNull("position")
    val saveId = json.textOrNull("saveId")
    private val sizes = json.getJSONArray("sizes").toLongs()
    private val done = json.getLong("done")
    private val total = sizes.sum()

    /** Length of each save on the bar. Empty while no size is known. */
    val segments: List<Int> = if (total > 0) sizes.map { onBar(it).coerceAtLeast(1) } else listOf()
    val barLength = segments.sum()
    val progress = if (total > 0) onBar(done.coerceIn(0, total)) else 0

    /** The first word of "Enviando Ravena", the only place that tells the direction. */
    val verb: String =
        title.substringBefore(' ').takeIf { it == SENDING || it == RECEIVING } ?: "Copiando"
    val isReceiving = verb == RECEIVING

    /** The phone that the save comes from. */
    val side: GlanceSide = when (verb) {
        SENDING -> GlanceSide.HERE
        RECEIVING -> GlanceSide.THERE
        else -> GlanceSide.UNKNOWN
    }

    /** Android measures progress in `Int`, too short for bytes. */
    private fun onBar(bytes: Long): Int = (bytes.toDouble() / total * BAR_LENGTH).toInt()

    private companion object {
        const val BAR_LENGTH = 10_000
        const val SENDING = "Enviando"
        const val RECEIVING = "Recebendo"
    }
}

/** `getString` turns a JSON null into the text "null". */
internal fun JSONObject.textOrNull(name: String): String? =
    if (isNull(name)) null else getString(name)

private fun JSONArray.toLongs(): List<Long> = List(length()) { getLong(it) }

/** Skips what it cannot read: one bad entry must not empty the widgets. */
private fun <T> JSONArray?.readAll(read: (JSONObject) -> T): List<T> {
    if (this == null) return listOf()
    return (0 until length()).mapNotNull { index ->
        try {
            read(getJSONObject(index))
        } catch (e: JSONException) {
            Log.w(LOG_TAG, "Entry of the glance ignored", e)
            null
        }
    }
}

/** What a widget follows. The name stays, to tell what is missing once it is gone. */
internal class Choice(val id: String, val name: String)

/** What has to outlive the process. */
internal class Memory(context: Context) {
    private val preferences =
        context.getSharedPreferences("shortcuts", Context.MODE_PRIVATE)

    var glance: Glance?
        get() = preferences.getString(GLANCE, null)?.let {
            try {
                Glance(JSONObject(it))
            } catch (e: JSONException) {
                Log.w(LOG_TAG, "Glance stored by another version", e)
                null
            }
        }
        set(value) = preferences.edit().putString(GLANCE, value?.toString()).apply()

    /** Android only tells when it changes. Null until then. */
    var hasTile: Boolean?
        get() = if (preferences.contains(TILE)) preferences.getBoolean(TILE, false) else null
        set(value) = preferences.edit().putBoolean(TILE, value == true).apply()

    var askedNotifications: Boolean
        get() = preferences.getBoolean(ASKED, false)
        set(value) = preferences.edit().putBoolean(ASKED, value).apply()

    /** The person lets Heimdall work with the app closed. */
    var worksAhead: Boolean
        get() = preferences.getBoolean(AHEAD, false)
        set(value) = preferences.edit().putBoolean(AHEAD, value).apply()

    /** It also leaves new versions on the other phone. */
    var sendsAhead: Boolean
        get() = preferences.getBoolean(SENDS_AHEAD, false)
        set(value) = preferences.edit().putBoolean(SENDS_AHEAD, value).apply()

    /** Android did not let that work turn on Wireless debugging. */
    var refusedAhead: Boolean
        get() = preferences.getBoolean(REFUSED_AHEAD, false)
        set(value) = preferences.edit().putBoolean(REFUSED_AHEAD, value).apply()

    /** What the person chose for the widget with this id. */
    fun choice(widget: Int): Choice? {
        val id = preferences.getString("$CHOICE_ID$widget", null) ?: return null
        return Choice(id, preferences.getString("$CHOICE_NAME$widget", null) ?: id)
    }

    fun choose(widget: Int, choice: Choice) = preferences.edit()
        .putString("$CHOICE_ID$widget", choice.id)
        .putString("$CHOICE_NAME$widget", choice.name)
        .apply()

    fun forgetChoices(widgets: IntArray) {
        val editor = preferences.edit()
        for (widget in widgets) editor.remove("$CHOICE_ID$widget").remove("$CHOICE_NAME$widget")
        editor.apply()
    }

    private companion object {
        const val CHOICE_ID = "choice-id-"
        const val CHOICE_NAME = "choice-name-"
        const val GLANCE = "glance"
        const val TILE = "tile"
        const val AHEAD = "works-ahead"
        const val SENDS_AHEAD = "sends-ahead"
        const val REFUSED_AHEAD = "refused-ahead"
        const val ASKED = "asked-notifications"
    }
}
