package dev.hades.heimdall.ponte

import android.content.Context
import org.json.JSONArray
import org.json.JSONObject

/** Chamado pelo Rust durante uma operação longa. */
fun interface Progresso {
    fun avancar(fase: String, feito: Long, total: Long)
}

/** Porta para `libheimdall_nucleo.so`. Funciona sem Activity e sem WebView. */
object Nucleo {
    init {
        System.loadLibrary("heimdall_nucleo")
    }

    /** Recebe um pedido em JSON e devolve um `Passo` em JSON. */
    @JvmStatic
    private external fun executar(pedido: String, progresso: Progresso): String

    fun pedir(
        contexto: Context,
        acao: String,
        progresso: Progresso = Progresso { _, _, _ -> },
        completar: JSONObject.() -> Unit = {},
    ): JSONObject {
        val pedido = JSONObject()
            .put("acao", acao)
            .put("dir", contexto.filesDir.absolutePath)
            .apply(completar)
        return JSONObject(executar(pedido.toString(), progresso))
    }

    fun registrar(contexto: Context, execucao: Execucao, passos: JSONArray): JSONObject =
        pedir(contexto, "registrar") {
            put(
                "registro",
                JSONObject()
                    .put("quando", execucao.quando)
                    .put("origem", execucao.origem)
                    .put("appAberto", execucao.appAberto)
                    .put("processo", android.os.Process.myPid())
                    .put("duracaoMs", System.currentTimeMillis() - execucao.quando)
                    .put("passos", passos),
            )
        }

    fun falha(nome: String, erro: Throwable): JSONObject =
        JSONObject()
            .put("nome", nome)
            .put("ok", false)
            .put("resumo", "${erro.javaClass.simpleName}: ${erro.message}")
}

class Execucao(val origem: String) {
    val quando = System.currentTimeMillis()
    val appAberto = PontePlugin.activityViva
}
