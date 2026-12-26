package dev.hades.heimdall.bridge

import android.content.ComponentName
import android.content.ContentResolver
import android.content.Context
import android.content.Intent
import android.database.ContentObserver
import android.net.Network
import android.provider.Settings
import android.service.quicksettings.TileService
import android.util.Log
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit

/** The switch of Android that starts `adbd` on the network. */
internal object WirelessDebugging {
    /** Hidden in the SDK; this is the value of `Settings.Global.ADB_WIFI_ENABLED`. */
    private const val SETTING = "adb_wifi_enabled"

    /** Android undoes a change it does not accept, usually within milliseconds. */
    private const val UNDO_WAIT_MS = 1_000L

    private const val SETTINGS_PACKAGE = "com.android.settings"
    private const val SETTINGS_TILE =
        "com.android.settings.development.qstile.DevelopmentTiles\$WirelessDebugging"
    private const val HIGHLIGHT = ":settings:fragment_args_key"
    private const val SETTINGS_ROW = "toggle_adb_wireless"

    /** The network that Android refused, until the person turns the switch on. */
    @Volatile
    private var refused: Network? = null

    /** Null when Android does not let us read it or never stored a value. */
    fun isOn(context: Context): Boolean? = read(context.contentResolver).also {
        if (it == true) refused = null
    }

    fun developerOptions(context: Context): Boolean =
        Settings.Global.getInt(
            context.contentResolver,
            Settings.Global.DEVELOPMENT_SETTINGS_ENABLED,
            0,
        ) == 1

    /**
     * Blocks for up to a second. Needs `WRITE_SECURE_SETTINGS`, granted through ADB
     * after the pairing. On a network the person never marked as trusted, Android
     * undoes the change and asks about it on the screen; trying again on the same
     * one would ask again at every request, so that waits for a new process.
     */
    @Synchronized
    fun turnOn(context: Context, wifi: Network?): Boolean {
        if (isOn(context) == true) return true
        if (wifi == null || wifi == refused || !developerOptions(context)) return false

        val settings = context.contentResolver
        val undone = CountDownLatch(1)
        val observer = object : ContentObserver(null) {
            override fun onChange(selfChange: Boolean) {
                if (read(settings) == false) undone.countDown()
            }
        }
        settings.registerContentObserver(Settings.Global.getUriFor(SETTING), false, observer)
        try {
            if (!Settings.Global.putInt(settings, SETTING, 1)) return false
            undone.await(UNDO_WAIT_MS, TimeUnit.MILLISECONDS)
        } catch (e: SecurityException) {
            Log.i(LOG_TAG, "Not allowed to turn on Wireless debugging", e)
            return false
        } finally {
            settings.unregisterContentObserver(observer)
        }
        val isOn = isOn(context) == true
        if (!isOn) refused = wifi
        return isOn
    }

    /**
     * Android has no public way into this screen. Its settings open it for a long
     * press on their own tile; versions that do not still show the developer
     * options with the row highlighted. Without `NO_HISTORY`, going back would
     * land on the developer options, which open the screen again.
     */
    fun screen(): Intent =
        Intent(TileService.ACTION_QS_TILE_PREFERENCES)
            .setPackage(SETTINGS_PACKAGE)
            .putExtra(Intent.EXTRA_COMPONENT_NAME, ComponentName(SETTINGS_PACKAGE, SETTINGS_TILE))
            .putExtra(HIGHLIGHT, SETTINGS_ROW)
            .addFlags(Intent.FLAG_ACTIVITY_NO_HISTORY)

    /** For makers whose settings have another package or refuse [screen]. */
    fun developerScreen(): Intent =
        Intent(Settings.ACTION_APPLICATION_DEVELOPMENT_SETTINGS).putExtra(HIGHLIGHT, SETTINGS_ROW)

    private fun read(settings: ContentResolver): Boolean? =
        try {
            Settings.Global.getInt(settings, SETTING) == 1
        } catch (_: Settings.SettingNotFoundException) {
            null
        } catch (e: SecurityException) {
            Log.i(LOG_TAG, "Android does not let us read Wireless debugging", e)
            null
        }
}
