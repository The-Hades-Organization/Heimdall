package dev.hades.heimdall.bridge

import android.annotation.SuppressLint
import android.app.StatusBarManager
import android.content.ComponentName
import android.content.Context
import android.graphics.drawable.Icon
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService
import android.util.Log
import androidx.annotation.RequiresApi

private const val STALE_AFTER_MS = 10 * 60 * 1000L
private const val STALE = "Toque para verificar"

/**
 * Not an active tile: Android binds it each time the panel opens, which is when an
 * old sentence has to give way, even with the app closed.
 */
class SyncTile : TileService() {
    override fun onTileAdded() {
        Memory(this).hasTile = true
    }

    override fun onTileRemoved() {
        Memory(this).hasTile = false
    }

    override fun onStartListening() {
        listening = this
        // Clearing the data of the app forgets that it was added.
        Memory(this).hasTile = true
        draw()
    }

    override fun onStopListening() {
        listening = null
    }

    override fun onDestroy() {
        if (listening === this) listening = null
        super.onDestroy()
    }

    private fun draw() {
        val tile = qsTile ?: return
        val copy = Surfaces.copy
        tile.state = if (copy == null) Tile.STATE_INACTIVE else Tile.STATE_ACTIVE
        val text = if (copy == null) atRest() else copy.position ?: copy.title
        tile.subtitle = text
        // The screen reader would otherwise say it is on or off.
        tile.stateDescription = text
        tile.updateTile()
    }

    private fun atRest(): String {
        val glance = Memory(this).glance ?: return STALE
        // A clock set back makes the age negative.
        val isFresh = System.currentTimeMillis() - glance.seenAt in 0..STALE_AFTER_MS
        return if (isFresh) glance.short else STALE
    }

    @SuppressLint("StartActivityAndCollapseDeprecated")
    override fun onClick() {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE) {
            startActivityAndCollapse(ShortcutActivity.press(this))
        } else {
            @Suppress("DEPRECATION")
            startActivityAndCollapse(ShortcutActivity.intent(this))
        }
    }

    internal companion object {
        /** Only between the two listening calls may the tile change. */
        @SuppressLint("StaticFieldLeak")
        private var listening: SyncTile? = null

        fun redraw() {
            listening?.draw()
        }

        /** Tells whether the tile is there in the end; null if Android could not ask. */
        @RequiresApi(Build.VERSION_CODES.TIRAMISU)
        fun add(context: Context, answer: (Boolean?) -> Unit) {
            context.getSystemService(StatusBarManager::class.java).requestAddTileService(
                ComponentName(context, SyncTile::class.java),
                "Heimdall",
                Icon.createWithResource(context, R.drawable.heimdall_mark),
                context.mainExecutor,
            ) { result ->
                val isThere = when (result) {
                    StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ADDED,
                    StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_ALREADY_ADDED,
                    -> true
                    StatusBarManager.TILE_ADD_REQUEST_RESULT_TILE_NOT_ADDED -> false
                    else -> null
                }
                if (isThere == null) {
                    Log.w(LOG_TAG, "Android could not ask about the tile: $result")
                } else {
                    Memory(context).hasTile = isThere
                }
                answer(isThere)
            }
        }
    }
}
