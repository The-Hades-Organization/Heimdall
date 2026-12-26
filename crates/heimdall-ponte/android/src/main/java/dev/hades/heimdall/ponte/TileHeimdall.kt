package dev.hades.heimdall.ponte

import android.content.ComponentName
import android.content.Context
import android.os.Build
import android.service.quicksettings.Tile
import android.service.quicksettings.TileService

class TileHeimdall : TileService() {
    override fun onStartListening() {
        val tile = qsTile ?: return
        val ativo = ServicoDeSincronia.executando
        tile.state = if (ativo) Tile.STATE_ACTIVE else Tile.STATE_INACTIVE
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.Q) {
            tile.subtitle = ServicoDeSincronia.ultimo(this)
        }
        tile.updateTile()
    }

    override fun onClick() {
        ServicoDeSincronia.iniciar(this, "tile")
    }

    companion object {
        fun atualizar(contexto: Context) {
            requestListeningState(contexto, ComponentName(contexto, TileHeimdall::class.java))
        }
    }
}
