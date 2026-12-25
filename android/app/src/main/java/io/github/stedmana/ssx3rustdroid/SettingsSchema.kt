package io.github.stedmana.ssx3rustdroid

import android.content.Context

/**
 * The options the in-game panel offers: the engine's `SSX3_*` keys
 * (`ssx3/docs/options.md`) and the front end's own (`RUSTDROID_*`), grouped
 * into pages and tabs. Each is one line in `settings.cfg` ([SettingsFile]);
 * the first choice whose value is "" is the default (choosing it removes the
 * key). Every key is described in `docs/settings.md`.
 */
object SettingsSchema {
    sealed interface Row {
        val key: String
        val label: String
        val help: String
    }

    data class Choice(
        override val key: String,
        override val label: String,
        override val help: String,
        val choices: List<Pair<String, String>>,
    ) : Row

    data class Group(val title: String?, val note: String?, val rows: List<Row>)

    /** Written by the GPU driver page (the Mesa options of a custom driver). */
    const val DRIVER_ENV_KEY = "RUSTDROID_VK_DRIVER_ENV"

    val display: List<Group> = listOf(
        Group(
            null, null,
            listOf(
                Choice(
                    "RUSTDROID_FRAME_RATE", "Frame rate",
                    "120 fps is experimental: it needs a fast phone and a 120 Hz screen, and some effects still run at " +
                        "60 Hz timing (docs/m8-120fps.md). Falls back to 60 when the screen stays at 60 Hz.",
                    listOf("" to "60 fps", "120" to "120 fps"),
                ),
                Choice(
                    "RUSTDROID_FRAMEGEN", "Frame generation",
                    "Experimental. MAKO-FG makes a frame between each two game frames: the game runs at 60 and the screen shows 120 (needs a 120 Hz screen; otherwise it stays off). " +
                        "It costs GPU time, so the game's own frame rate can drop where the GPU was already busy. " +
                        "The model (about 100 KB, MAKO FG by Eugenio Segala, CC BY-NC 4.0: non-commercial use only) is downloaded when you turn this on.",
                    listOf("" to "Off", "mako" to "MAKO-FG ×2 (experimental)"),
                ),
                Choice(
                    "RUSTDROID_FRAMEGEN_FLOW", "Frame generation: motion search",
                    "How finely the frame generation looks for motion, as a share of the screen. Lower is faster and coarser.",
                    listOf("" to "50%", "25" to "25%", "75" to "75%", "100" to "100%"),
                ),
                Choice(
                    "SSX3_RESOLUTION", "Render resolution",
                    "How big the 3D image is drawn, as a share of the screen's width and height, then scaled up to fill it. Lower is faster; 75% is 56% of the pixels, 50% is 25%.",
                    listOf("" to "100%", "50" to "50%", "60" to "60%", "75" to "75%", "150" to "150%", "200" to "200%"),
                ),
                Choice(
                    "SSX3_UPSCALE", "Upscaling",
                    "With a render resolution below 100%: a sharper filter for the 3D image, or an experimental temporal upscaler that uses the last frames; the HUD and menus are drawn at the screen's full size.",
                    listOf("" to "Off", "spatial" to "Sharper filter", "gsr2" to "Temporal (experimental)"),
                ),
                Choice(
                    "SSX3_ASPECT", "Aspect ratio",
                    "Fill widens the 3D view to the screen. 16:9 and 4:3 keep that shape with bars.",
                    listOf("" to "Fill", "16:9" to "16:9", "4:3" to "4:3"),
                ),
                Choice(
                    "SSX3_HUD", "HUD layout",
                    "Widescreen puts the race HUD at the screen's edges and fills menu backgrounds. 4:3 keeps them in a centred box.",
                    listOf("" to "Widescreen", "4:3" to "4:3"),
                ),
                Choice(
                    "SSX3_FOV", "Field of view", "Relative to the game's.",
                    listOf(
                        "" to "Standard", "0.9" to "-10%", "1.1" to "+10%", "1.2" to "+20%",
                        "1.3" to "+30%", "1.4" to "+40%", "1.5" to "+50%",
                    ),
                ),
                Choice(
                    "SSX3_ANISO", "Anisotropic filtering",
                    "Sharper textures at a glancing angle (for texture-pack replacements, which have mipmaps).",
                    listOf("" to "16x", "1" to "Off", "2" to "2x", "4" to "4x", "8" to "8x"),
                ),
                Choice(
                    "RUSTDROID_MATCH_REFRESH", "Match the screen to the frame rate",
                    "Ask the screen for 60 Hz or 120 Hz (Android 11+, screens that support it).",
                    listOf("" to "On", "0" to "Off"),
                ),
                Choice(
                    "RUSTDROID_FPS", "Show FPS",
                    "Frame rate, 1% low and frame time, with a small graph. On a second screen (AYN Thor) it can go there.",
                    listOf(
                        "" to "Off", "top-left" to "Top left", "top-right" to "Top right",
                        "bottom-left" to "Bottom left", "bottom-right" to "Bottom right", "companion" to "Second screen",
                    ),
                ),
            ),
        ),
    )

    val modern: List<Group> = listOf(
        Group(
            null, "Off by default: they cost GPU time on a phone.",
            listOf(
                Choice("SSX3_AA", "Anti-aliasing", "FXAA on the final image.", listOf("" to "Off", "fxaa" to "FXAA")),
                Choice("SSX3_AO", "Ambient occlusion", "Contact shadows from the depth buffer.", listOf("" to "Off", "1" to "On")),
                Choice(
                    "SSX3_BLOOM", "Bloom", "The glow around bright areas.",
                    listOf("" to "Original", "modern" to "Modern", "off" to "Off"),
                ),
                Choice("SSX3_SNOW", "Snow sparkle", "Glints on the snow.", listOf("" to "Off", "1" to "On")),
                Choice(
                    "SSX3_SHADOWS", "Real-time lighting",
                    "Experimental: a sun with shadows instead of the baked lighting. Expensive.",
                    listOf("" to "Off", "1" to "On"),
                ),
                Choice(
                    "SSX3_LOD_BIAS", "Texture sharpness", "Mipmap bias for texture-pack replacements.",
                    listOf("" to "Standard", "0.5" to "Soft", "-0.5" to "Sharp", "-1" to "Sharper"),
                ),
            ),
        ),
    )

    val game: List<Group> = listOf(
        Group(
            null, null,
            listOf(
                Choice(
                    "SSX3_CATCHUP", "Keep speed when slow",
                    "When the phone cannot keep up, run extra updates so game time and sound stay real-time.",
                    listOf("" to "On", "0" to "Off"),
                ),
                Choice("SSX3_SKIP_MOVIES", "Intro movies", "The EA, THX and intro movies at start.", listOf("" to "Skip", "0" to "Play")),
                Choice(
                    "SSX3_PAD2", "Second player",
                    "Plug in pad 2 (a second controller drives it, for Multi Play).",
                    listOf("" to "Off", "1" to "On"),
                ),
            ),
        ),
    )

    val controls: List<Group> = listOf(
        Group(
            "Touch controls", "Shown over the game when no controller is in use.",
            listOf(
                Choice(
                    "RUSTDROID_TOUCH", "Touch controls", "",
                    listOf("" to "Auto", "on" to "Always", "off" to "Off"),
                ),
                Choice(
                    "RUSTDROID_TOUCH_OPACITY", "Opacity", "",
                    listOf("" to "50%", "30" to "30%", "40" to "40%", "60" to "60%", "80" to "80%", "100" to "100%"),
                ),
                Choice(
                    "RUSTDROID_TOUCH_SCALE", "Size", "",
                    listOf("" to "100%", "75" to "75%", "125" to "125%", "150" to "150%"),
                ),
            ),
        ),
        Group(
            "Second screen (AYN Thor)", "What the bottom screen shows. Off puts the touch pad back over the game.",
            listOf(
                Choice(
                    "RUSTDROID_DUAL_SCREEN", "Use a second screen", "",
                    listOf("" to "Auto", "off" to "Off"),
                ),
                Choice(
                    "RUSTDROID_COMPANION", "Bottom screen shows",
                    "Map and controls: the live race map in races, the touch pad in menus. Map only: no touch controls at all. Blank: a black screen.",
                    listOf("" to "Map and controls", "pad" to "Controls only", "map-only" to "Map only", "off" to "Blank"),
                ),
                Choice("RUSTDROID_MAP_VIEW", "Map view", "", listOf("" to "Whole course", "follow" to "Follow me")),
                Choice("RUSTDROID_MAP_STYLE", "Map style", "", listOf("" to "Smooth", "pixel" to "Pixel art")),
            ),
        ),
    )

    /** Every key the panel's pages own (for "Reset"). */
    fun allKeys(): List<String> =
        (display + modern + game + controls).flatMap { it.rows }.map { it.key } + DRIVER_ENV_KEY

    /**
     * The old "Game rate" row wrote `SSX3_TICK_HZ`; the frame rate row
     * (`RUSTDROID_FRAME_RATE`) now sets it, with the display. Move a value the
     * old row wrote, so the two cannot disagree.
     */
    fun migrate(context: Context) {
        val v = SettingsFile.read(context)
        val tick = v["SSX3_TICK_HZ"] ?: return
        if (v.containsKey("RUSTDROID_FRAME_RATE") || tick !in setOf("", "60", "120")) return
        runCatching {
            SettingsFile.write(
                context,
                mapOf("RUSTDROID_FRAME_RATE" to tick.takeIf { it == "120" }, "SSX3_TICK_HZ" to null),
            )
        }
    }
}
