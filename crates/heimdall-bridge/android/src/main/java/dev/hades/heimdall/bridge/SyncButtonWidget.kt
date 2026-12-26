package dev.hades.heimdall.bridge

import android.widget.RemoteViews

/** A button for the home screen: what it does and for how many saves. */
class SyncButtonWidget : HeimdallWidget() {
    override fun variants(scene: Scene, id: Int): List<Variant> = listOf(
        Variant(40, 40) { scene.tiny(scene.look.button, scene.look.onButton) },
        Variant(130, 40) { strip(scene) },
    )

    private fun strip(scene: Scene): RemoteViews {
        val views = scene.views(R.layout.heimdall_strip)
        val color = scene.look.onButton
        views.setShape(R.id.heimdall_widget, scene.look.button)
        views.setShape(R.id.heimdall_icon, 0)
        views.setIcon(scene, R.id.heimdall_icon, scene.buttonIconOrMark(), color)
        views.show(R.id.heimdall_icon, !scene.isLarge)
        views.setTextViewText(R.id.heimdall_title, title(scene))
        views.setTextOrHide(R.id.heimdall_seen, detail(scene))
        views.paintText(scene, R.id.heimdall_title, color)
        views.paintText(scene, R.id.heimdall_seen, color)
        views.setCopyBar(scene.copy)
        views.pressOnTap(scene)
        return views
    }

    private fun Scene.buttonIconOrMark(): Int =
        if (copy != null || action == null) icon else buttonIcon

    private fun title(scene: Scene): String =
        scene.copy?.verb ?: scene.verb ?: scene.short

    private fun detail(scene: Scene): String? {
        val moment = scene.compared
        val questions = scene.saves.count { it.side == GlanceSide.QUESTION }
        return when {
            scene.copy != null || moment == null || scene.isStale -> scene.seen
            scene.isAllSame -> "Iguais $moment"
            scene.tone == GlanceTone.ACTION -> "${scene.word} $moment"
            questions > 0 -> "${Scene.savesText(questions)} $moment"
            else -> scene.seen
        }
    }
}
