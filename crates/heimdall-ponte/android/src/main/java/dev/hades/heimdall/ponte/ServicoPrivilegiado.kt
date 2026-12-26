package dev.hades.heimdall.ponte

import android.content.Context
import android.os.Build
import androidx.annotation.Keep
import kotlin.system.exitProcess

/**
 * Roda com uid shell, em um processo criado pelo Shizuku. Não aceita caminhos:
 * só repassa um nome ao Rust, que recusa o que não for `heimdall-spike-*.tmp`.
 */
class ServicoPrivilegiado() : IServicoPrivilegiado.Stub() {
    /** O Shizuku 13 ou mais novo prefere este construtor. */
    @Keep
    constructor(contexto: Context) : this() {
        NucleoPrivilegiado.contexto = contexto
    }

    override fun ciclo(nome: String): String {
        NucleoPrivilegiado.carregar()
        return NucleoPrivilegiado.ciclo(nome)
    }

    override fun recusas(): String {
        NucleoPrivilegiado.carregar()
        return NucleoPrivilegiado.recusas()
    }

    override fun destroy() {
        exitProcess(0)
    }
}

internal object NucleoPrivilegiado {
    private const val BIBLIOTECA = "heimdall_nucleo"
    private var carregada = false
    var contexto: Context? = null

    @JvmStatic
    external fun ciclo(nome: String): String

    @JvmStatic
    external fun recusas(): String

    /**
     * O classloader criado pelo Shizuku inclui o APK no caminho nativo, então
     * `loadLibrary` deve bastar. A reserva lê a biblioteca direto do APK.
     */
    @Synchronized
    fun carregar() {
        if (carregada) return
        try {
            System.loadLibrary(BIBLIOTECA)
        } catch (e: UnsatisfiedLinkError) {
            val apk = contexto?.applicationInfo?.sourceDir ?: throw traduzir(e)
            try {
                System.load("$apk!/lib/${Build.SUPPORTED_ABIS[0]}/lib$BIBLIOTECA.so")
            } catch (_: UnsatisfiedLinkError) {
                throw traduzir(e)
            }
        }
        carregada = true
    }

    /** O Binder só leva ao app alguns tipos de exceção; este é um deles. */
    private fun traduzir(e: UnsatisfiedLinkError) =
        IllegalStateException("Biblioteca Rust não carregou: ${e.message}")
}
