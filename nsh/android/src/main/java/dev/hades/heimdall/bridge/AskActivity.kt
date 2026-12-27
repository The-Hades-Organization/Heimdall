package dev.hades.heimdall.bridge

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.content.IntentSender
import android.os.Bundle
import android.os.Handler
import android.os.Looper
import androidx.activity.result.ActivityResult
import androidx.activity.result.IntentSenderRequest
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
import androidx.activity.result.contract.ActivityResultContracts.StartIntentSenderForResult
import androidx.appcompat.app.AppCompatActivity

/**
 * Has nothing to show: it asks for permissions, or opens a screen, and takes the answer
 * that the activity of Native Shell has nowhere to give. Only for the main thread.
 */
class AskActivity : AppCompatActivity() {
    private val permissions = registerForActivityResult(RequestMultiplePermissions()) {
        end(ActivityResult(Activity.RESULT_OK, null))
    }
    private val screen = registerForActivityResult(StartActivityForResult(), ::end)
    private val outside = registerForActivityResult(StartIntentSenderForResult(), ::end)

    /** What this one asks, until it is answered. */
    private var question: Question? = null

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val question = waiting.firstOrNull()
        val isRecreated = savedInstanceState != null
        // Of a process that is gone, with whoever asked, or of a question already answered.
        // Only a new one may come first to a question.
        if (question == null || question.isAsked != isRecreated) return finish()
        question.isAsked = true
        this.question = question
        when {
            // The answer to what is already open still comes here.
            isRecreated -> Unit
            question.screen != null -> screen.launch(question.screen)
            question.outside != null ->
                outside.launch(IntentSenderRequest.Builder(question.outside).build())
            else -> permissions.launch(question.permissions.toTypedArray())
        }
    }

    private fun end(result: ActivityResult) {
        val answered = question
        question = null
        finish()
        if (answered != null) conclude(applicationContext, answered, result)
    }

    /** Closed with the app, for example from the recent apps: no answer will come. */
    override fun onDestroy() {
        super.onDestroy()
        if (isFinishing) question?.let { conclude(applicationContext, it, CANCELED) }
        question = null
    }

    private class Question(
        val permissions: List<String>,
        val screen: Intent?,
        /** A screen of another app, which only that app can open. */
        val outside: IntentSender?,
        val answer: (ActivityResult) -> Unit,
    ) {
        /** An activity took it. */
        var isAsked = false

        /** Android was told to open one. */
        var isStarted = false
    }

    companion object {
        private val mainHandler = Handler(Looper.getMainLooper())
        private val CANCELED = ActivityResult(Activity.RESULT_CANCELED, null)

        /** Android refuses, without a word, to open it when the person has just left. */
        private const val OPENS_WITHIN_MS = 5_000L

        /** The first one is on the screen. */
        private val waiting = ArrayDeque<Question>()

        fun askPermissions(context: Context, permissions: List<String>, then: () -> Unit) =
            ask(context, Question(permissions, null, null) { then() })

        fun open(context: Context, screen: Intent, then: (ActivityResult) -> Unit) =
            ask(context, Question(listOf(), screen, null, then))

        fun open(context: Context, outside: IntentSender, then: (ActivityResult) -> Unit) =
            ask(context, Question(listOf(), null, outside, then))

        private fun ask(context: Context, question: Question) {
            waiting.addLast(question)
            if (waiting.size == 1) start(context, question)
        }

        /** Once for each question, or the next ones would wait for good. */
        private fun conclude(context: Context, question: Question, result: ActivityResult) {
            if (!waiting.remove(question)) return
            question.answer(result)
            // Unless the answer already asked it.
            waiting.firstOrNull()?.takeIf { !it.isStarted }?.let { start(context, it) }
        }

        private fun start(context: Context, question: Question) {
            question.isStarted = true
            val giveUp = { if (!question.isAsked) conclude(context, question, CANCELED) }
            mainHandler.postDelayed(giveUp, OPENS_WITHIN_MS)
            val intent = Intent(context, AskActivity::class.java)
            context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
    }
}
