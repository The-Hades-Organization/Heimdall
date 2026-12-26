package dev.hades.heimdall.ponte

import android.content.ComponentName
import android.content.Context
import android.content.ServiceConnection
import android.content.pm.PackageManager
import android.os.IBinder
import app.tauri.plugin.JSObject
import java.util.concurrent.CompletableFuture
import java.util.concurrent.CountDownLatch
import java.util.concurrent.TimeUnit
import java.util.concurrent.TimeoutException
import org.json.JSONObject
import rikka.shizuku.Shizuku

/** Leva o núcleo Rust até um processo com uid shell. */
object AcessoShizuku {
    private const val PACOTE = "moe.shizuku.privileged.api"

    fun estado(contexto: Context): JSObject {
        val estado = JSObject()
        val versao = try {
            contexto.packageManager.getPackageInfo(PACOTE, 0).versionName
        } catch (_: PackageManager.NameNotFoundException) {
            return estado.put("instalado", false)
        }
        estado.put("instalado", true).put("versao", versao)
        try {
            if (Shizuku.pingBinder()) {
                estado.put("ativo", true)
                    .put("permitido", permitido())
                    .put("uid", Shizuku.getUid())
            }
        } catch (_: RuntimeException) {
            // O Shizuku parou entre as chamadas; a próxima leitura corrige.
        }
        return estado
    }

    private fun permitido() =
        Shizuku.checkSelfPermission() == PackageManager.PERMISSION_GRANTED

    fun pedirPermissao() {
        check(Shizuku.pingBinder()) { "Inicie o Shizuku primeiro" }
        check(!Shizuku.isPreV11()) { "Atualize o Shizuku" }
        if (permitido()) return
        check(!Shizuku.shouldShowRequestPermissionRationale()) {
            "Permissão negada. Libere o Heimdall teste dentro do Shizuku"
        }
        Shizuku.requestPermission(4781)
    }

    /** Bloqueia; não chamar na thread principal. */
    fun testar(contexto: Context): List<JSONObject> {
        esperarBinder()
        check(permitido()) { "Falta a permissão do Shizuku" }

        val argumentos = Shizuku.UserServiceArgs(
            ComponentName(contexto.packageName, ServicoPrivilegiado::class.java.name),
        )
            .daemon(false)
            .tag("heimdall-saves")
            .processNameSuffix("saves")
            .version(versaoInstalada(contexto))
        val ligacao = Ligacao()
        Shizuku.bindUserService(argumentos, ligacao)
        try {
            val servico = try {
                ligacao.servico.get(15, TimeUnit.SECONDS)
            } catch (_: TimeoutException) {
                error("O Shizuku não iniciou o serviço privilegiado em 15 s")
            }
            val id = java.lang.Long.toHexString(System.currentTimeMillis())
            return listOf(
                JSONObject(servico.ciclo("heimdall-spike-$id.tmp")),
                JSONObject(servico.recusas()),
            )
        } finally {
            Shizuku.unbindUserService(argumentos, ligacao, true)
        }
    }

    /** Com o app fechado, o Shizuku só entrega o binder depois que o processo nasce. */
    private fun esperarBinder() {
        val chegou = CountDownLatch(1)
        val ouvinte = Shizuku.OnBinderReceivedListener { chegou.countDown() }
        Shizuku.addBinderReceivedListenerSticky(ouvinte)
        try {
            check(chegou.await(8, TimeUnit.SECONDS)) { "Shizuku parado ou sem resposta" }
        } finally {
            Shizuku.removeBinderReceivedListener(ouvinte)
        }
    }

    /** Muda a cada instalação, para o Shizuku não reaproveitar código antigo. */
    private fun versaoInstalada(contexto: Context): Int =
        (contexto.packageManager.getPackageInfo(contexto.packageName, 0).lastUpdateTime / 1000)
            .toInt()

    private class Ligacao : ServiceConnection {
        val servico = CompletableFuture<IServicoPrivilegiado>()

        override fun onServiceConnected(nome: ComponentName?, binder: IBinder?) {
            servico.complete(IServicoPrivilegiado.Stub.asInterface(binder))
        }

        override fun onServiceDisconnected(nome: ComponentName?) {
            servico.completeExceptionally(IllegalStateException("O serviço privilegiado caiu"))
        }
    }
}
