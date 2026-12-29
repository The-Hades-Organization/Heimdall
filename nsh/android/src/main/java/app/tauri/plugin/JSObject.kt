package app.tauri.plugin

import org.json.JSONObject

/** Stands in for the class of Tauri, from 1.x, that the Kotlin layer of the app still uses. */
class JSObject : JSONObject {
    constructor() : super()

    constructor(json: String) : super(json)

    override fun put(name: String, value: Boolean): JSObject {
        super.put(name, value)
        return this
    }

    override fun put(name: String, value: Int): JSObject {
        super.put(name, value)
        return this
    }

    override fun put(name: String, value: Long): JSObject {
        super.put(name, value)
        return this
    }

    override fun put(name: String, value: Double): JSObject {
        super.put(name, value)
        return this
    }

    override fun put(name: String, value: Any?): JSObject {
        super.put(name, value)
        return this
    }
}
