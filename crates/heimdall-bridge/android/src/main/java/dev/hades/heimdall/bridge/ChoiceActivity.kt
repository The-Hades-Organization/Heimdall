package dev.hades.heimdall.bridge

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.content.Context
import android.content.Intent
import android.content.res.Configuration
import android.os.Bundle
import android.view.View
import android.view.ViewGroup
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.ImageView
import android.widget.ListView
import android.widget.TextView
import androidx.appcompat.app.AppCompatActivity
import androidx.core.view.ViewCompat
import androidx.core.view.WindowCompat
import androidx.core.view.WindowInsetsCompat

/**
 * Which game or save a widget follows. Android opens it when the widget is placed and
 * from its menu; the widget itself does when it has nothing to follow.
 */
class ChoiceActivity : AppCompatActivity() {
    private class Option(
        val choice: Choice,
        val about: String?,
        val packageName: String,
    )

    private var widget = AppWidgetManager.INVALID_APPWIDGET_ID

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        widget = intent.getIntExtra(
            AppWidgetManager.EXTRA_APPWIDGET_ID,
            AppWidgetManager.INVALID_APPWIDGET_ID,
        )
        // Leaving without a choice gives up on placing the widget.
        setResult(RESULT_CANCELED, answer())
        // Other apps can open this screen, so the id may be anything.
        val kind = Widgets.kindOf(this, widget)
            ?.takeIf { it == WidgetKind.GAME || it == WidgetKind.SAVE }
        if (kind == null) {
            finish()
            return
        }
        setContentView(R.layout.heimdall_choice)
        keepOffTheBars()
        val isGame = kind == WidgetKind.GAME
        title = if (isGame) "Qual jogo este widget mostra?" else "Qual save este widget mostra?"
        findViewById<TextView>(R.id.heimdall_choice_title).text = title
        val options = if (isGame) games() else saves()
        if (options.isEmpty()) showEmpty(isGame) else showOptions(kind, options)
    }

    /** The ones with saves first, then the others on this phone. */
    private fun games(): List<Option> {
        val known = Memory(this).glance?.games.orEmpty().map {
            Option(Choice(it.id, it.name), Scene.savesText(it.saves.size), it.packageName)
        }
        val others = InstalledGames.names(this)
            .filter { (id) -> known.none { it.choice.id == id } }
            .map { (id, packageName, name) -> Option(Choice(id, name), null, packageName) }
        return known + others
    }

    private fun saves(): List<Option> = Memory(this).glance?.games.orEmpty().flatMap { game ->
        game.saves.map { Option(Choice(it.id, it.name), game.name, game.packageName) }
    }

    private fun showEmpty(isGame: Boolean) {
        val text = findViewById<TextView>(R.id.heimdall_choice_empty)
        text.text = when {
            isGame -> "Nenhum jogo compatível neste celular. Instale um e tente de novo."
            // Without another phone, the list never comes.
            Memory(this).glance?.isUnpaired == true -> "Pareie com o outro celular primeiro."
            else ->
                "O Heimdall ainda não leu os saves. Abra o app, espere a lista aparecer e " +
                    "toque no widget."
        }
        text.visibility = View.VISIBLE
        val button = findViewById<Button>(R.id.heimdall_choice_open)
        button.visibility = View.VISIBLE
        button.setOnClickListener {
            // Keeps the widget, which asks again when tapped.
            setResult(RESULT_OK, answer())
            redraw()
            startActivity(ShortcutActivity.appIntent(this))
            finish()
        }
    }

    private fun showOptions(kind: WidgetKind, options: List<Option>) {
        val current = Memory(this).choice(widget)?.id
        val list = findViewById<ListView>(R.id.heimdall_choice_list)
        list.adapter = object : ArrayAdapter<Option>(this, R.layout.heimdall_choice_row, options) {
            override fun getView(position: Int, convertView: View?, parent: ViewGroup): View {
                val row = convertView
                    ?: layoutInflater.inflate(R.layout.heimdall_choice_row, parent, false)
                fill(row, options[position], options[position].choice.id == current)
                return row
            }
        }
        list.setOnItemClickListener { _, _, position, _ -> choose(kind, options[position]) }
    }

    private fun fill(row: View, option: Option, isCurrent: Boolean) {
        val icon = row.findViewById<ImageView>(R.id.heimdall_choice_icon)
        val picture = InstalledGames.picture(this, option.packageName)
        if (picture == null) {
            icon.setImageResource(R.drawable.heimdall_game)
        } else {
            icon.setImageBitmap(picture)
        }
        row.findViewById<TextView>(R.id.heimdall_choice_name).text = option.choice.name
        val about = row.findViewById<TextView>(R.id.heimdall_choice_about)
        about.text = option.about
        about.visibility = if (option.about == null) View.GONE else View.VISIBLE
        row.findViewById<View>(R.id.heimdall_choice_check).visibility =
            if (isCurrent) View.VISIBLE else View.INVISIBLE
        ViewCompat.setStateDescription(row, if (isCurrent) "Escolhido" else null)
    }

    private fun choose(kind: WidgetKind, option: Option) {
        Memory(this).choose(widget, option.choice)
        redraw(kind)
        setResult(RESULT_OK, answer())
        finish()
    }

    private fun redraw(kind: WidgetKind? = Widgets.kindOf(this, widget)) {
        kind?.provider?.update(this, AppWidgetManager.getInstance(this), intArrayOf(widget))
    }

    private fun answer() = Intent().putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, widget)

    /** Android 15 on draws the app under the bars of the system. */
    private fun keepOffTheBars() {
        val screen = findViewById<View>(R.id.heimdall_choice)
        val padding = screen.paddingLeft
        WindowCompat.setDecorFitsSystemWindows(window, false)
        ViewCompat.setOnApplyWindowInsetsListener(screen) { view, insets ->
            val bars = insets.getInsets(
                WindowInsetsCompat.Type.systemBars() or WindowInsetsCompat.Type.displayCutout(),
            )
            view.setPadding(
                padding + bars.left,
                padding + bars.top,
                padding + bars.right,
                padding + bars.bottom,
            )
            insets
        }
        val night = resources.configuration.uiMode and Configuration.UI_MODE_NIGHT_MASK
        val controller = WindowCompat.getInsetsController(window, screen)
        controller.isAppearanceLightStatusBars = night != Configuration.UI_MODE_NIGHT_YES
        controller.isAppearanceLightNavigationBars = night != Configuration.UI_MODE_NIGHT_YES
    }

    internal companion object {
        /** The id as request code: Android ignores the extras when it tells two apart. */
        fun open(context: Context, widget: Int): PendingIntent = PendingIntent.getActivity(
            context,
            widget,
            Intent(context, ChoiceActivity::class.java)
                .putExtra(AppWidgetManager.EXTRA_APPWIDGET_ID, widget)
                // Otherwise the choice left open for another widget would come back.
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TASK),
            PendingIntent.FLAG_IMMUTABLE or PendingIntent.FLAG_UPDATE_CURRENT,
        )
    }
}
