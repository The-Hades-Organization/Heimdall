package dev.hades.heimdall.bridge

import android.app.Activity
import android.content.Context
import android.content.Intent
import android.os.Bundle
import androidx.activity.result.ActivityResult
import androidx.activity.result.contract.ActivityResultContracts.RequestMultiplePermissions
import androidx.activity.result.contract.ActivityResultContracts.StartActivityForResult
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

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val question = waiting.firstOrNull()
        when {
            // Of a process that is gone, with whoever asked.
            question == null -> finish()
            // Recreated: the answer to what is already open still comes here.
            savedInstanceState != null -> Unit
            question.screen != null -> screen.launch(question.screen)
            else -> permissions.launch(question.permissions.toTypedArray())
        }
    }

    private fun end(result: ActivityResult) {
        val question = waiting.removeFirstOrNull()
        val isNextWaiting = waiting.isNotEmpty()
        finish()
        question?.answer?.invoke(result)
        if (isNextWaiting) start(applicationContext)
    }

    private class Question(
        val permissions: List<String>,
        val screen: Intent?,
        val answer: (ActivityResult) -> Unit,
    )

    companion object {
        /** The first one is on the screen. */
        private val waiting = ArrayDeque<Question>()

        fun askPermissions(context: Context, permissions: List<String>, then: () -> Unit) =
            ask(context, Question(permissions, null) { then() })

        fun open(context: Context, screen: Intent, then: (ActivityResult) -> Unit) =
            ask(context, Question(listOf(), screen, then))

        private fun ask(context: Context, question: Question) {
            waiting.addLast(question)
            if (waiting.size == 1) start(context)
        }

        private fun start(context: Context) {
            val intent = Intent(context, AskActivity::class.java)
            context.startActivity(intent.addFlags(Intent.FLAG_ACTIVITY_NEW_TASK))
        }
    }
}
