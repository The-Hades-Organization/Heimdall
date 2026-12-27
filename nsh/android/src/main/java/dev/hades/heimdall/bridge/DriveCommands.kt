package dev.hades.heimdall.bridge

import android.content.Context
import android.util.Log
import androidx.core.content.edit
import app.tauri.annotation.Command
import app.tauri.plugin.Invoke
import app.tauri.plugin.JSObject
import com.google.android.gms.auth.api.identity.AuthorizationRequest
import com.google.android.gms.auth.api.identity.AuthorizationResult
import com.google.android.gms.auth.api.identity.ClearTokenRequest
import com.google.android.gms.auth.api.identity.Identity
import com.google.android.gms.common.ConnectionResult
import com.google.android.gms.common.GoogleApiAvailability
import com.google.android.gms.common.api.ApiException
import com.google.android.gms.common.api.CommonStatusCodes
import com.google.android.gms.common.api.Scope

/**
 * Sign-in to the Google Drive of the person, only for the hidden folder of the app. None of
 * it needs a screen but [driveSignIn]. The token goes to Rust and stays in memory: no file,
 * log or event has it. Play services keep what renews it. Only for the main thread.
 */
internal class DriveCommands(private val context: Context) {
    // Not the account, which Google does not tell.
    private val memory = memoryOf(context)

    private var isOn: Boolean
        get() = memory.getBoolean(ON, false)
        set(value) = memory.edit { putBoolean(ON, value) }

    /** After signing out, the next time asks which account. */
    private var asksAccount: Boolean
        get() = memory.getBoolean(ASKS_ACCOUNT, false)
        set(value) = memory.edit { putBoolean(ASKS_ACCOUNT, value) }

    /** The last token given, to be forgotten by Play services on the way out. */
    private var given: String? = null

    /** Without the network. */
    @Command
    fun driveState(invoke: Invoke) = invoke.tell(
        when {
            !hasPlayServices() -> NO_SERVICES
            isOn -> SIGNED_IN
            else -> SIGNED_OUT
        },
    )

    /** `refused` is a token that Drive did not take, so that the same one does not come back. */
    @Command
    fun driveToken(invoke: Invoke) {
        if (!isOn) return invoke.tell(NEEDS_PERSON)
        if (!hasPlayServices()) return invoke.tell(NO_SERVICES)
        val refused = invoke.getArgs().optString("refused")
        if (refused.isEmpty()) return authorize(invoke)
        forget(refused) { authorize(invoke) }
    }

    private fun authorize(invoke: Invoke) {
        client().authorize(request()).addOnCompleteListener { task ->
            val result = if (task.isSuccessful) task.result else null
            when {
                result == null -> invoke.tell(reason(task.exception))
                // The person may have signed out meanwhile.
                result.hasResolution() || !isOn -> invoke.tell(NEEDS_PERSON)
                else -> invoke.signedIn(result)
            }
        }
    }

    /** Opens the screen of Google if the person has not allowed it yet. */
    @Command
    fun driveSignIn(invoke: Invoke) {
        if (!hasPlayServices()) return invoke.tell(NO_SERVICES)
        client().authorize(request(asksAccount)).addOnCompleteListener { task ->
            val result = if (task.isSuccessful) task.result else null
            val question = result?.pendingIntent
            when {
                result == null -> invoke.tell(reason(task.exception))
                !result.hasResolution() || question == null -> invoke.signedIn(result)
                else -> AskActivity.open(context, question.intentSender) { answer ->
                    // A failure at Google also comes as a refusal, with the reason inside.
                    val data = answer.data ?: return@open invoke.tell(REFUSED)
                    try {
                        invoke.signedIn(client().getAuthorizationResultFromIntent(data))
                    } catch (e: ApiException) {
                        invoke.tell(reason(e))
                    }
                }
            }
        }
    }

    /**
     * Only on this phone. Taking the access back at Google would also sign out the other
     * phone, and may erase what is there.
     */
    @Command
    fun driveSignOut(invoke: Invoke) {
        isOn = false
        asksAccount = true
        setAuto(false)
        val token = given ?: return invoke.resolve()
        given = null
        forget(token) { invoke.resolve() }
    }

    /** Whether new saves go by themselves, with the app closed. */
    @Command
    fun driveAuto(invoke: Invoke) {
        val ahead = Memory(context)
        if (ahead.refusedAhead && WirelessDebugging.isOn(context) == true) {
            ahead.refusedAhead = false
        }
        invoke.resolve(
            JSObject().put("on", isAuto(context)).put("refused", ahead.refusedAhead),
        )
    }

    @Command
    fun setDriveAuto(invoke: Invoke) {
        setAuto(isOn && invoke.getArgs().getBoolean("on"))
        invoke.resolve()
    }

    private fun setAuto(isAuto: Boolean) {
        memory.edit { putBoolean(AUTO, isAuto) }
        // It tries again from here.
        if (isAuto) Memory(context).refusedAhead = false
        AheadJob.keepScheduled(context)
    }

    private fun Invoke.signedIn(result: AuthorizationResult) {
        // The person may leave the box of a permission unmarked.
        val isGranted = SCOPE in result.grantedScopes
        val token = result.accessToken?.takeIf { isGranted } ?: return tell(REFUSED)
        isOn = true
        asksAccount = false
        given = token
        resolve(JSObject().put("state", SIGNED_IN).put("token", token))
    }

    private fun Invoke.tell(state: String) = resolve(JSObject().put("state", state))

    private fun forget(token: String, then: () -> Unit) {
        val request = ClearTokenRequest.builder().setToken(token).build()
        client().clearToken(request).addOnCompleteListener { then() }
    }

    private fun client() = Identity.getAuthorizationClient(context)

    private fun request(asksAccount: Boolean = false): AuthorizationRequest {
        val request = AuthorizationRequest.builder().setRequestedScopes(listOf(Scope(SCOPE)))
        if (asksAccount) request.setPrompt(AuthorizationRequest.Prompt.SELECT_ACCOUNT)
        return request.build()
    }

    private fun hasPlayServices(): Boolean {
        val found = GoogleApiAvailability.getInstance().isGooglePlayServicesAvailable(context)
        return found == ConnectionResult.SUCCESS
    }

    private fun reason(error: Exception?): String {
        val code = (error as? ApiException)?.statusCode
        // The code says enough, and the message may have the account.
        Log.w(LOG_TAG, "Google Drive: ${code ?: error?.javaClass?.simpleName}")
        return when (code) {
            CommonStatusCodes.CANCELED -> REFUSED
            CommonStatusCodes.NETWORK_ERROR, CommonStatusCodes.TIMEOUT -> OFFLINE
            CommonStatusCodes.DEVELOPER_ERROR -> NOT_SET_UP
            CommonStatusCodes.SIGN_IN_REQUIRED, CommonStatusCodes.INVALID_ACCOUNT,
            CommonStatusCodes.RESOLUTION_REQUIRED -> NEEDS_PERSON
            CommonStatusCodes.API_NOT_CONNECTED -> NO_SERVICES
            else -> FAILED
        }
    }

    companion object {
        private const val AUTO = "auto"

        fun isAuto(context: Context) = memoryOf(context).getBoolean(AUTO, false)

        private fun memoryOf(context: Context) =
            context.getSharedPreferences("drive", Context.MODE_PRIVATE)

        const val SCOPE = "https://www.googleapis.com/auth/drive.appdata"
        const val ON = "on"
        const val ASKS_ACCOUNT = "asks_account"

        // The same names are in `drive.rs`.
        const val SIGNED_IN = "signedIn"
        const val SIGNED_OUT = "signedOut"
        const val NEEDS_PERSON = "needsPerson"
        const val REFUSED = "refused"
        const val NO_SERVICES = "noServices"
        const val OFFLINE = "offline"
        const val NOT_SET_UP = "notSetUp"
        const val FAILED = "failed"
    }
}
