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

    override fun toString(): String = json.toString()
}

/** `CopyGlance` in `heimdall-types`: a copy under way. */
internal class CopyGlance(json: JSONObject) {
    val title: String = json.getString("title")
    val position = json.textOrNull("position")
    private val sizes = json.getJSONArray("sizes").toLongs()
    private val done = json.getLong("done")
    private val total = sizes.sum()

    /** Length of each save on the bar. Empty while no size is known. */
    val segments: List<Int> = if (total > 0) sizes.map { onBar(it).coerceAtLeast(1) } else listOf()
    val barLength = segments.sum()
    val progress = if (total > 0) onBar(done.coerceIn(0, total)) else 0

    /** Android measures progress in `Int`, too short for bytes. */
    private fun onBar(bytes: Long): Int = (bytes.toDouble() / total * BAR_LENGTH).toInt()

    private companion object {
        const val BAR_LENGTH = 10_000
    }
}

/** `getString` turns a JSON null into the text "null". */
internal fun JSONObject.textOrNull(name: String): String? =
    if (isNull(name)) null else getString(name)

private fun JSONArray.toLongs(): List<Long> = List(length()) { getLong(it) }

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

    private companion object {
        const val GLANCE = "glance"
        const val TILE = "tile"
        const val ASKED = "asked-notifications"
    }
}
