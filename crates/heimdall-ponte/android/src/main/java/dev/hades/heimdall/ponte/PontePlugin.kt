package dev.hades.heimdall.ponte

import android.Manifest
import android.app.Activity
import android.app.StatusBarManager
import android.appwidget.AppWidgetManager
import android.content.ComponentName
import android.content.pm.PackageManager
import android.graphics.drawable.Icon
import android.os.Build
import android.webkit.WebView
import androidx.appcompat.app.AppCompatActivity
import androidx.core.app.ActivityCompat
import androidx.core.app.NotificationManagerCompat
import app.tauri.annotation.Command
import app.tauri.annotation.TauriPlugin
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import app.tauri.plugin.Plugin

private const val REDE_LOCAL = "android.permission.ACCESS_LOCAL_NETWORK"

@TauriPlugin
class PontePlugin(private val activity: Activity) : Plugin(activity) {
    override fun load(webView: WebView) {
        activityViva = true
    }

    override fun onDestroy(activity: AppCompatActivity) {
        activityViva = false
    }

    @Command
    fun estado(invoke: Invoke) {
        invoke.resolve(
            JSObject()
                .put("aparelho", "${Build.MANUFACTURER} ${Build.MODEL}")
                .put("sdk", Build.VERSION.SDK_INT)
                .put("dir", activity.filesDir.absolutePath)
                .put(
                    "notificacoes",
                    NotificationManagerCompat.from(activity).areNotificationsEnabled(),
                )
                .put("redeLocal", Build.VERSION.SDK_INT < 37 || temPermissao(REDE_LOCAL))
                .put("executando", ServicoDeSincronia.executando)
                .put("shizuku", AcessoShizuku.estado(activity)),
        )
    }

    @Command
    fun cores(invoke: Invoke) {
        val resposta = JSObject()
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.S) {
            resposta.put("claro", paleta(CLARO)).put("escuro", paleta(ESCURO))
        }
        invoke.resolve(resposta)
    }

    private fun paleta(papeis: Map<String, Int>): JSObject {
        val saida = JSObject()
        for ((papel, recurso) in papeis) {
            saida.put(papel, String.format("#%06x", activity.getColor(recurso) and 0xFFFFFF))
        }
        return saida
    }

    @Command
    fun pedirPermissoes(invoke: Invoke) {
        val faltam = buildList {
            if (Build.VERSION.SDK_INT >= 33) add(Manifest.permission.POST_NOTIFICATIONS)
            if (Build.VERSION.SDK_INT >= 37) add(REDE_LOCAL)
        }.filterNot(::temPermissao)
        // O resultado aparece na próxima leitura de `estado`.
        if (faltam.isNotEmpty()) {
            ActivityCompat.requestPermissions(activity, faltam.toTypedArray(), 4780)
        }
        invoke.resolve()
    }

    @Command
    fun pedirShizuku(invoke: Invoke) {
        try {
            AcessoShizuku.pedirPermissao()
            invoke.resolve()
        } catch (e: Exception) {
            invoke.reject(e.message)
        }
    }

    @Command
    fun iniciarSaves(invoke: Invoke) {
        ServicoDeSincronia.iniciar(activity, "app", "saves")
        invoke.resolve()
    }

    @Command
    fun iniciarTrabalho(invoke: Invoke) {
        ServicoDeSincronia.iniciar(activity, "app", "trabalho")
        invoke.resolve()
    }

    @Command
    fun iniciarRede(invoke: Invoke) {
        ServicoDeSincronia.iniciar(activity, "app", "rede")
        invoke.resolve()
    }

    @Command
    fun adicionarTile(invoke: Invoke) {
        if (Build.VERSION.SDK_INT < 33) {
            invoke.reject("Adicione pelo editor das configurações rápidas")
            return
        }
        activity.getSystemService(StatusBarManager::class.java).requestAddTileService(
            ComponentName(activity, TileHeimdall::class.java),
            activity.getString(R.string.heimdall_tile),
            Icon.createWithResource(activity, R.drawable.heimdall_sinal),
            activity.mainExecutor,
        ) {}
        invoke.resolve()
    }

    @Command
    fun adicionarWidget(invoke: Invoke) {
        val gerente = AppWidgetManager.getInstance(activity)
        val alvo = ComponentName(activity, WidgetHeimdall::class.java)
        if (gerente.isRequestPinAppWidgetSupported) {
            gerente.requestPinAppWidget(alvo, null, null)
            invoke.resolve()
        } else {
            invoke.reject("Adicione pelo menu de widgets da tela inicial")
        }
    }

    private fun temPermissao(nome: String) =
        activity.checkSelfPermission(nome) == PackageManager.PERMISSION_GRANTED

    companion object {
        /** Há uma Activity do app neste processo? */
        @Volatile
        var activityViva = false
            private set

        private val CLARO by lazy {
            mapOf(
                "primaria" to android.R.color.system_accent1_600,
                "sobre-primaria" to android.R.color.system_accent1_0,
                "recipiente" to android.R.color.system_accent1_100,
                "sobre-recipiente" to android.R.color.system_accent1_900,
                "fundo" to android.R.color.system_neutral1_10,
                "cartao" to android.R.color.system_neutral1_50,
                "texto" to android.R.color.system_neutral1_900,
                "texto-suave" to android.R.color.system_neutral2_700,
                "linha" to android.R.color.system_neutral2_200,
            )
        }

        private val ESCURO by lazy {
            mapOf(
                "primaria" to android.R.color.system_accent1_200,
                "sobre-primaria" to android.R.color.system_accent1_800,
                "recipiente" to android.R.color.system_accent1_700,
                "sobre-recipiente" to android.R.color.system_accent1_100,
                "fundo" to android.R.color.system_neutral1_900,
                "cartao" to android.R.color.system_neutral1_800,
                "texto" to android.R.color.system_neutral1_100,
                "texto-suave" to android.R.color.system_neutral2_200,
                "linha" to android.R.color.system_neutral2_700,
            )
        }
    }
}
