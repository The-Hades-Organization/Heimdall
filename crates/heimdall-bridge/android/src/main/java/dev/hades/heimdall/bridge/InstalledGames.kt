package dev.hades.heimdall.bridge

import android.content.Context
import android.content.pm.PackageManager
import android.graphics.Bitmap
import android.util.Base64
import android.util.Log
import androidx.core.graphics.drawable.toBitmap
import app.tauri.plugin.JSObject
import java.io.ByteArrayOutputStream
import java.util.concurrent.ConcurrentHashMap
import org.json.JSONArray

/** Games present on this phone, with the icon the system shows. */
internal object InstalledGames {
    /** 40dp at Android's highest density (640 dpi). */
    private const val ICON_SIZE_PX = 160

    /** Names and packages match `Game` in heimdall-types. */
    private val PACKAGES = listOf(
        "stardew" to "com.chucklefish.stardewvalley",
        "terraria" to "com.and.games505.TerrariaPaid",
        "theotown" to "info.flowersoft.theotown.theotown",
    )

    private class Icon(val updatedAt: Long, val url: String)

    private val icons = ConcurrentHashMap<String, Icon>()

    private class Picture(val updatedAt: Long, val bitmap: Bitmap)

    /** Small, because a widget goes to the home screen in one message of limited size. */
    private const val WIDGET_ICON_SIZE_PX = 112

    private val pictures = ConcurrentHashMap<String, Picture>()

    /** Icon for the widgets. Null when the game is not on this phone. */
    fun picture(context: Context, packageName: String): Bitmap? {
        val packages = context.packageManager
        val updatedAt = updatedAt(packages, packageName) ?: return null
        pictures[packageName]?.let { if (it.updatedAt == updatedAt) return it.bitmap }
        return try {
            packages.getApplicationIcon(packageName)
                .toBitmap(WIDGET_ICON_SIZE_PX, WIDGET_ICON_SIZE_PX)
                .also { pictures[packageName] = Picture(updatedAt, it) }
        } catch (e: PackageManager.NameNotFoundException) {
            Log.w(LOG_TAG, "Game uninstalled during the check", e)
            null
        } catch (e: RuntimeException) {
            Log.w(LOG_TAG, "Could not draw the game icon", e)
            null
        }
    }

    fun packageOf(game: String): String = PACKAGES.first { it.first == game }.second

    /** Id, package and name of each game on this phone. */
    fun names(context: Context): List<Triple<String, String, String>> =
        PACKAGES.mapNotNull { (game, packageName) ->
            try {
                val packages = context.packageManager
                val info = packages.getApplicationInfo(packageName, 0)
                Triple(game, packageName, packages.getApplicationLabel(info).toString())
            } catch (_: PackageManager.NameNotFoundException) {
                null
            }
        }

    /** Draws icons; do not call on the main thread. */
    fun list(context: Context): JSONArray {
        val installed = JSONArray()
        for ((game, packageName) in PACKAGES) {
            val updatedAt = updatedAt(context.packageManager, packageName) ?: continue
            installed.put(
                JSObject()
                    .put("game", game)
                    .put("icon", icon(context.packageManager, packageName, updatedAt)),
            )
        }
        return installed
    }

    private fun updatedAt(packages: PackageManager, packageName: String): Long? =
        try {
            packages.getPackageInfo(packageName, 0).lastUpdateTime
        } catch (_: PackageManager.NameNotFoundException) {
            null
        }

    /** The list is still useful without an icon: the interface has a stand-in. */
    private fun icon(packages: PackageManager, packageName: String, updatedAt: Long): String? {
        icons[packageName]?.let { if (it.updatedAt == updatedAt) return it.url }
        val url = try {
            draw(packages, packageName)
        } catch (e: PackageManager.NameNotFoundException) {
            Log.w(LOG_TAG, "Game uninstalled during the check", e)
            return null
        } catch (e: RuntimeException) {
            Log.w(LOG_TAG, "Could not draw the game icon", e)
            return null
        }
        icons[packageName] = Icon(updatedAt, url)
        return url
    }

    private fun draw(packages: PackageManager, packageName: String): String {
        val image = packages.getApplicationIcon(packageName)
            .toBitmap(ICON_SIZE_PX, ICON_SIZE_PX)
        val png = ByteArrayOutputStream()
        image.compress(Bitmap.CompressFormat.PNG, 100, png)
        return "data:image/png;base64," + Base64.encodeToString(png.toByteArray(), Base64.NO_WRAP)
    }
}
