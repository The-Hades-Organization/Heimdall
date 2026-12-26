package dev.hades.heimdall.ponte

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.widget.RemoteViews

class WidgetHeimdall : AppWidgetProvider() {
    override fun onUpdate(contexto: Context, gerente: AppWidgetManager, ids: IntArray) {
        gerente.updateAppWidget(ids, montar(contexto))
    }

    companion object {
        fun atualizar(contexto: Context) {
            AppWidgetManager.getInstance(contexto)?.updateAppWidget(
                ComponentName(contexto, WidgetHeimdall::class.java),
                montar(contexto),
            )
        }

        private fun montar(contexto: Context): RemoteViews {
            // O toque inicia o serviço sem passar por Activity nem receiver.
            val tocar = PendingIntent.getForegroundService(
                contexto,
                0,
                ServicoDeSincronia.intent(contexto, "widget"),
                PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
            )
            return RemoteViews(contexto.packageName, R.layout.heimdall_widget).apply {
                setTextViewText(R.id.heimdall_situacao, ServicoDeSincronia.ultimo(contexto))
                setOnClickPendingIntent(R.id.heimdall_raiz, tocar)
            }
        }
    }
}
