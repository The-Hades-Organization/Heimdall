package dev.hades.heimdall.bridge

import android.app.Activity
import android.app.Application
import android.content.ContentProvider
import android.content.ContentValues
import android.database.Cursor
import android.net.Uri
import android.os.Bundle

/** Follows the activity of the interface, which is not ours to change. */
class ScreenWatch : ContentProvider(), Application.ActivityLifecycleCallbacks {
    /** Runs before anything else of the app, whatever Android started it for. */
    override fun onCreate(): Boolean {
        StandardError.toLog()
        (context?.applicationContext as? Application)?.registerActivityLifecycleCallbacks(this)
        return true
    }

    /** The camera, a permission or the choice of a widget is not the interface. */
    private inline fun onInterface(activity: Activity, run: () -> Unit) {
        if (activity.javaClass.`package`?.name != ScreenWatch::class.java.`package`?.name) run()
    }

    override fun onActivityCreated(activity: Activity, savedInstanceState: Bundle?) =
        onInterface(activity) { NshBridge.onCreated(activity) }

    override fun onActivityStarted(activity: Activity) =
        onInterface(activity) { NshBridge.onStarted(activity) }

    override fun onActivityResumed(activity: Activity) =
        onInterface(activity) { NshBridge.onResumed(activity) }

    override fun onActivityPaused(activity: Activity) =
        onInterface(activity) { NshBridge.onPaused(activity) }

    override fun onActivityStopped(activity: Activity) =
        onInterface(activity) { NshBridge.onStopped(activity) }

    override fun onActivitySaveInstanceState(activity: Activity, outState: Bundle) = Unit

    override fun onActivityDestroyed(activity: Activity) =
        onInterface(activity) { NshBridge.onDestroyed(activity) }

    override fun query(
        uri: Uri,
        projection: Array<String>?,
        selection: String?,
        selectionArgs: Array<String>?,
        sortOrder: String?,
    ): Cursor? = null

    override fun getType(uri: Uri): String? = null

    override fun insert(uri: Uri, values: ContentValues?): Uri? = null

    override fun delete(uri: Uri, selection: String?, selectionArgs: Array<String>?): Int = 0

    override fun update(
        uri: Uri,
        values: ContentValues?,
        selection: String?,
        selectionArgs: Array<String>?,
    ): Int = 0
}
