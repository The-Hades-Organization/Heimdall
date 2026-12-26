package dev.hades.heimdall.bridge

import android.R.color as Resource
import android.content.Context
import android.os.Build
import androidx.annotation.ColorInt
import androidx.annotation.ColorRes
import androidx.annotation.RequiresApi
import androidx.core.graphics.ColorUtils
import app.tauri.plugin.JSObject
import java.util.Locale

/** Material 3 roles used by the interface, taken from the wallpaper. */
internal object SystemColors {
    private class Role(val name: String, @ColorRes val light: Int, @ColorRes val dark: Int)

    /** Tones from 0 to 100, on the Material scale. */
    private class Neutral(val name: String, val light: Double, val dark: Double)

    private class Fixed(val name: String, @ColorInt val light: Int, @ColorInt val dark: Int)

    /** `{light, dark}` with `role: "#rrggbb"`; empty before Android 12. */
    fun read(context: Context): JSObject = when {
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.UPSIDE_DOWN_CAKE ->
            themes(context, systemRoles())
        Build.VERSION.SDK_INT >= Build.VERSION_CODES.S -> paletteThemes(context)
        else -> JSObject()
    }

    private fun themes(context: Context, roles: List<Role>): JSObject {
        val light = JSObject()
        val dark = JSObject()
        for (role in roles) {
            light.put(role.name, toHex(context.getColor(role.light)))
            dark.put(role.name, toHex(context.getColor(role.dark)))
        }
        return JSObject().put("light", light).put("dark", dark)
    }

    @RequiresApi(Build.VERSION_CODES.UPSIDE_DOWN_CAKE)
    private fun systemRoles() = listOf(
        Role("primary", Resource.system_primary_light, Resource.system_primary_dark),
        Role("on-primary", Resource.system_on_primary_light, Resource.system_on_primary_dark),
        Role(
            "primary-container",
            Resource.system_primary_container_light,
            Resource.system_primary_container_dark,
        ),
        Role(
            "on-primary-container",
            Resource.system_on_primary_container_light,
            Resource.system_on_primary_container_dark,
        ),
        Role("secondary", Resource.system_secondary_light, Resource.system_secondary_dark),
        Role(
            "secondary-container",
            Resource.system_secondary_container_light,
            Resource.system_secondary_container_dark,
        ),
        Role(
            "on-secondary-container",
            Resource.system_on_secondary_container_light,
            Resource.system_on_secondary_container_dark,
        ),
        Role("tertiary", Resource.system_tertiary_light, Resource.system_tertiary_dark),
        Role(
            "on-tertiary",
            Resource.system_on_tertiary_light,
            Resource.system_on_tertiary_dark,
        ),
        Role(
            "tertiary-container",
            Resource.system_tertiary_container_light,
            Resource.system_tertiary_container_dark,
        ),
        Role(
            "on-tertiary-container",
            Resource.system_on_tertiary_container_light,
            Resource.system_on_tertiary_container_dark,
        ),
        Role("error", Resource.system_error_light, Resource.system_error_dark),
        Role("on-error", Resource.system_on_error_light, Resource.system_on_error_dark),
        Role(
            "error-container",
            Resource.system_error_container_light,
            Resource.system_error_container_dark,
        ),
        Role(
            "on-error-container",
            Resource.system_on_error_container_light,
            Resource.system_on_error_container_dark,
        ),
        Role(
            "surface-container-low",
            Resource.system_surface_container_low_light,
            Resource.system_surface_container_low_dark,
        ),
        Role(
            "surface-container",
            Resource.system_surface_container_light,
            Resource.system_surface_container_dark,
        ),
        Role(
            "surface-container-high",
            Resource.system_surface_container_high_light,
            Resource.system_surface_container_high_dark,
        ),
        Role(
            "surface-container-highest",
            Resource.system_surface_container_highest_light,
            Resource.system_surface_container_highest_dark,
        ),
        Role(
            "surface-bright",
            Resource.system_surface_bright_light,
            Resource.system_surface_bright_dark,
        ),
        Role("on-surface", Resource.system_on_surface_light, Resource.system_on_surface_dark),
        Role(
            "on-surface-variant",
            Resource.system_on_surface_variant_light,
            Resource.system_on_surface_variant_dark,
        ),
    ) + INVERSE

    /** Android 12 and 13 only have the palettes; the roles come from Material tones. */
    @RequiresApi(Build.VERSION_CODES.S)
    private fun paletteThemes(context: Context): JSObject {
        val themes = themes(context, paletteRoles())
        val light = themes.getJSONObject("light")
        val dark = themes.getJSONObject("dark")
        val neutral = context.getColor(Resource.system_neutral1_600)
        for (role in SURFACES) {
            light.put(role.name, toHex(withTone(neutral, role.light)))
            dark.put(role.name, toHex(withTone(neutral, role.dark)))
        }
        for (role in ERROR) {
            light.put(role.name, toHex(role.light))
            dark.put(role.name, toHex(role.dark))
        }
        return themes
    }

    @RequiresApi(Build.VERSION_CODES.S)
    private fun paletteRoles() = listOf(
        Role("primary", Resource.system_accent1_600, Resource.system_accent1_200),
        Role("on-primary", Resource.system_accent1_0, Resource.system_accent1_800),
        Role("primary-container", Resource.system_accent1_100, Resource.system_accent1_700),
        Role("on-primary-container", Resource.system_accent1_700, Resource.system_accent1_100),
        Role("secondary", Resource.system_accent2_600, Resource.system_accent2_200),
        Role("secondary-container", Resource.system_accent2_100, Resource.system_accent2_700),
        Role("on-secondary-container", Resource.system_accent2_700, Resource.system_accent2_100),
        Role("tertiary", Resource.system_accent3_600, Resource.system_accent3_200),
        Role("on-tertiary", Resource.system_accent3_0, Resource.system_accent3_800),
        Role("tertiary-container", Resource.system_accent3_100, Resource.system_accent3_700),
        Role("on-tertiary-container", Resource.system_accent3_700, Resource.system_accent3_100),
        Role("on-surface", Resource.system_neutral1_900, Resource.system_neutral1_100),
        Role("on-surface-variant", Resource.system_neutral2_700, Resource.system_neutral2_200),
    ) + INVERSE

    /** Not among the system roles, but the palette has their exact Material tones. */
    @get:RequiresApi(Build.VERSION_CODES.S)
    private val INVERSE
        get() = listOf(
            Role("inverse-surface", Resource.system_neutral1_800, Resource.system_neutral1_100),
            Role("inverse-on-surface", Resource.system_neutral1_50, Resource.system_neutral1_800),
        )

    /** Tones the system palette does not provide. */
    private val SURFACES = listOf(
        Neutral("surface-container-low", 96.0, 10.0),
        Neutral("surface-container", 94.0, 12.0),
        Neutral("surface-container-high", 92.0, 17.0),
        Neutral("surface-container-highest", 90.0, 22.0),
        Neutral("surface-bright", 98.0, 24.0),
    )

    /** Material's default red: before Android 14 the system does not provide it. */
    private val ERROR = listOf(
        Fixed("error", 0xBA1A1A, 0xFFB4AB),
        Fixed("on-error", 0xFFFFFF, 0x690005),
        Fixed("error-container", 0xFFDAD6, 0x93000A),
        Fixed("on-error-container", 0x93000A, 0xFFDAD6),
    )

    /** The Material tone is the CIELAB L*. */
    @ColorInt
    private fun withTone(@ColorInt color: Int, tone: Double): Int {
        val lab = DoubleArray(3)
        ColorUtils.colorToLAB(color, lab)
        return ColorUtils.LABToColor(tone, lab[1], lab[2])
    }

    private fun toHex(@ColorInt color: Int): String =
        String.format(Locale.ROOT, "#%06x", color and 0xFFFFFF)
}
