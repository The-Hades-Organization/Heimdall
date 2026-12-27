package dev.hades.heimdall

import android.app.Activity
import android.os.Bundle
import dev.hades.heimdall.bridge.ShortcutActivity

/**
 * The screen of Heimdall until 1.5. The icons that the person had put on the home screen
 * still point here, and launchers remove those that point to nothing. The name cannot change.
 */
class MainActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        startActivity(ShortcutActivity.appIntent(this))
        finish()
    }
}
