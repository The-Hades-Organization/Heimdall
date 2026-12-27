package app.tauri.plugin

/** One call of a command. Only the first answer counts. */
class Invoke(
    private val args: JSObject,
    private val answer: (value: String?, error: String?) -> Unit,
) {
    private var isAnswered = false

    fun getArgs(): JSObject = args

    fun resolve(data: JSObject? = null) = finish((data ?: "null").toString(), null)

    fun reject(message: String?) = finish(null, message.orEmpty())

    @Synchronized
    private fun finish(value: String?, error: String?) {
        if (isAnswered) return
        isAnswered = true
        answer(value, error)
    }
}
