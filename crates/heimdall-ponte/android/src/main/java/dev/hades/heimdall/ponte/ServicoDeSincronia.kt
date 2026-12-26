package dev.hades.heimdall.ponte

import android.app.Notification
import android.app.PendingIntent
import android.app.Service
import android.content.Context
import android.content.Intent
import android.content.pm.ServiceInfo
import android.os.Handler
import android.os.IBinder
import android.os.Looper
import android.os.SystemClock
import android.util.Log
import androidx.core.app.NotificationChannelCompat
import androidx.core.app.NotificationCompat
import androidx.core.app.NotificationManagerCompat
import androidx.core.app.ServiceCompat
import kotlin.concurrent.thread
import org.json.JSONArray

/** Roda o núcleo Rust em primeiro plano, com ou sem o app aberto. */
class ServicoDeSincronia : Service() {
    override fun onBind(intent: Intent?): IBinder? = null

    override fun onStartCommand(intent: Intent?, flags: Int, startId: Int): Int {
        // Todo startForegroundService exige um startForeground, mesmo repetido.
        ServiceCompat.startForeground(
            this,
            EM_ANDAMENTO,
            notificacao("Preparando", 0, 0),
            ServiceInfo.FOREGROUND_SERVICE_TYPE_DATA_SYNC,
        )
        if (executando) return START_NOT_STICKY
        executando = true

        val execucao = Execucao(intent?.getStringExtra(ORIGEM) ?: "app")
        val acoes = intent?.getStringArrayExtra(ACOES) ?: arrayOf("trabalho", "saves", "rede")
        avisarSuperficies()
        thread(name = "heimdall-nucleo") {
            val resumo = try {
                executar(execucao, acoes)
            } catch (e: Throwable) {
                Log.e("Heimdall", "execução", e)
                "Falhou: ${e.message}"
            }
            Handler(Looper.getMainLooper()).post { terminar(resumo) }
        }
        return START_NOT_STICKY
    }

    private fun executar(execucao: Execucao, acoes: Array<String>): String {
        var ultima = 0L
        val progresso = Progresso { fase, feito, total ->
            val agora = SystemClock.elapsedRealtime()
            // O sistema descarta atualizações rápidas demais.
            if (executando && (feito == total || agora - ultima > 250)) {
                ultima = agora
                notificar(EM_ANDAMENTO, notificacao(fase, feito, total))
            }
        }
        val passos = JSONArray()
        for (acao in acoes) {
            try {
                if (acao == "saves") {
                    notificar(EM_ANDAMENTO, notificacao("Testando os saves", 0, 0))
                    AcessoShizuku.testar(this).forEach { passos.put(it) }
                } else {
                    passos.put(Nucleo.pedir(this, acao, progresso))
                }
            } catch (e: Throwable) {
                Log.e("Heimdall", acao, e)
                passos.put(Nucleo.falha(if (acao == "saves") "Acesso aos saves" else acao, e))
            }
        }
        val salvo = Nucleo.registrar(this, execucao, passos)
        check(salvo.optBoolean("ok")) { salvo.optString("resumo") }

        val todos = (0 until passos.length()).map(passos::getJSONObject)
        val falhas = todos.count { !it.optBoolean("ok") && !it.optBoolean("pulado") }
        return if (falhas == 0) "Concluído" else "$falhas com erro"
    }

    private fun terminar(resumo: String) {
        executando = false
        getSharedPreferences(PREFS, MODE_PRIVATE).edit().putString(ULTIMO, resumo).apply()
        ServiceCompat.stopForeground(this, ServiceCompat.STOP_FOREGROUND_REMOVE)
        notificar(
            RESULTADO,
            base().setContentTitle("Heimdall").setContentText(resumo).setAutoCancel(true).build(),
        )
        avisarSuperficies()
        stopSelf()
    }

    // Android 15+: dataSync tem um limite diário de tempo.
    override fun onTimeout(startId: Int, fgsType: Int) = terminar("Interrompido pelo sistema")

    private fun avisarSuperficies() {
        TileHeimdall.atualizar(this)
        WidgetHeimdall.atualizar(this)
    }

    private fun notificar(id: Int, notificacao: Notification) {
        try {
            NotificationManagerCompat.from(this).notify(id, notificacao)
        } catch (_: SecurityException) {
            // Sem a permissão o trabalho continua, só não aparece.
        }
    }

    private fun notificacao(fase: String, feito: Long, total: Long): Notification =
        base()
            .setContentTitle(fase)
            .setProgress(total.toInt(), feito.toInt(), total == 0L)
            .setOngoing(true)
            .setForegroundServiceBehavior(NotificationCompat.FOREGROUND_SERVICE_IMMEDIATE)
            .build()

    private fun base(): NotificationCompat.Builder {
        NotificationManagerCompat.from(this).createNotificationChannel(
            NotificationChannelCompat.Builder(CANAL, NotificationManagerCompat.IMPORTANCE_LOW)
                .setName("Sincronização")
                .build(),
        )
        val abrir = packageManager.getLaunchIntentForPackage(packageName)?.let {
            PendingIntent.getActivity(this, 0, it, PendingIntent.FLAG_IMMUTABLE)
        }
        return NotificationCompat.Builder(this, CANAL)
            .setSmallIcon(R.drawable.heimdall_sinal)
            .setOnlyAlertOnce(true)
            .setContentIntent(abrir)
    }

    companion object {
        private const val CANAL = "sincronia"
        private const val EM_ANDAMENTO = 1
        private const val RESULTADO = 2
        private const val ORIGEM = "origem"
        private const val ACOES = "acoes"
        private const val PREFS = "heimdall"
        private const val ULTIMO = "ultimo"

        @Volatile
        var executando = false
            private set

        fun intent(contexto: Context, origem: String, vararg acoes: String): Intent =
            Intent(contexto, ServicoDeSincronia::class.java)
                .putExtra(ORIGEM, origem)
                .apply { if (acoes.isNotEmpty()) putExtra(ACOES, arrayOf(*acoes)) }

        fun ultimo(contexto: Context): String =
            if (executando) {
                "Trabalhando"
            } else {
                contexto.getSharedPreferences(PREFS, Context.MODE_PRIVATE)
                    .getString(ULTIMO, null) ?: "Pronto"
            }

        /** Inicia o serviço. A recusa do sistema também é um resultado do teste. */
        fun iniciar(contexto: Context, origem: String, vararg acoes: String) {
            try {
                contexto.startForegroundService(intent(contexto, origem, *acoes))
            } catch (e: IllegalStateException) {
                // ForegroundServiceStartNotAllowedException (Android 12+).
                Nucleo.registrar(
                    contexto,
                    Execucao(origem),
                    JSONArray().put(Nucleo.falha("Iniciar o serviço", e)),
                )
            }
        }
    }
}
