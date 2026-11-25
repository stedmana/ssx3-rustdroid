package io.github.stedmana.ssx3rustdroid

import android.app.Activity
import android.app.ActivityManager
import android.graphics.Color
import android.graphics.Typeface
import android.os.Bundle
import android.text.InputType
import android.util.TypedValue
import android.view.View
import android.view.inputmethod.EditorInfo
import android.widget.AdapterView
import android.widget.ArrayAdapter
import android.widget.Button
import android.widget.EditText
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.Spinner
import android.widget.TextView
import android.widget.Toast

/**
 * The settings screen: the game's options (the engine's `SSX3_*` keys,
 * `ssx3/docs/options.md`) and the front end's own (`RUSTDROID_*`), written to
 * `settings.cfg` ([SettingsFile]) as soon as they change. The game reads the
 * file when it starts, so changes apply at the next start. Every key is
 * described in `docs/settings.md`.
 *
 * Plain Views, no AndroidX: a list of rows, each a label, a line of help and
 * a spinner (or a text field for paths). The first choice whose value is ""
 * is the default: choosing it removes the key from the file.
 */
class SettingsActivity : Activity() {
    private sealed interface Row {
        val key: String
        val label: String
        val help: String
    }

    private data class Choice(
        override val key: String,
        override val label: String,
        override val help: String,
        val choices: List<Pair<String, String>>,
    ) : Row

    private data class Text(
        override val key: String,
        override val label: String,
        override val help: String,
        val hint: String,
    ) : Row

    private data class Section(val title: String, val note: String? = null)

    private val layout: List<Any> = listOf(
        Section("Game"),
        Choice(
            "RUSTDROID_FRAME_RATE", "Frame rate",
            "120 fps: the game updates 120 times a second on a 120 Hz screen (no interpolation). Experimental: " +
                "needs a fast phone and the system's refresh rate at 120 Hz; some effects still run at 60 Hz timing " +
                "(docs/m8-120fps.md). Falls back to 60 when the screen stays at 60 Hz.",
            listOf("" to "60 fps", "120" to "120 fps (experimental)"),
        ),
        Choice(
            "SSX3_CATCHUP", "Keep speed when slow",
            "When the phone cannot keep up, run extra updates so game time and sound stay real-time.",
            listOf("" to "On", "0" to "Off (the game slows down)"),
        ),
        Choice(
            "SSX3_SKIP_MOVIES", "Intro movies",
            "The EA, THX and intro movies at start.",
            listOf("" to "Skip", "0" to "Play"),
        ),
        Choice(
            "SSX3_PAD2", "Second player",
            "Plug in pad 2 (a second controller drives it, for Multi Play).",
            listOf("" to "Off", "1" to "On"),
        ),
        Section("Display"),
        Choice(
            "SSX3_RESOLUTION", "Render resolution",
            "The share of the screen's pixels the game is drawn at (scaled up to fill it). Lower is faster.",
            listOf("" to "100%", "50" to "50%", "75" to "75%", "150" to "150%", "200" to "200%"),
        ),
        Choice(
            "SSX3_ASPECT", "Aspect ratio",
            "Fill: the 3D view is widened to the screen. 16:9 and 4:3 keep that shape with bars.",
            listOf("" to "Fill the screen (widescreen)", "16:9" to "16:9", "4:3" to "4:3 (original)"),
        ),
        Choice(
            "SSX3_HUD", "HUD layout",
            "On a wide screen. Widescreen: the race HUD goes to the screen's edges and menu backgrounds fill the " +
                "screen, nothing is stretched. 4:3: the HUD and menus stay in a centred 4:3 box.",
            listOf("" to "Widescreen", "4:3" to "4:3 (original)"),
        ),
        Choice(
            "SSX3_FOV", "Field of view",
            "Relative to the game's.",
            listOf(
                "" to "Standard", "0.9" to "-10%", "1.1" to "+10%", "1.2" to "+20%",
                "1.3" to "+30%", "1.4" to "+40%", "1.5" to "+50%",
            ),
        ),
        Choice(
            "SSX3_ANISO", "Anisotropic filtering",
            "Sharper textures at a glancing angle (texture-pack replacements, which have mipmaps).",
            listOf("" to "16x", "1" to "Off", "2" to "2x", "4" to "4x", "8" to "8x"),
        ),
        Choice(
            "RUSTDROID_MATCH_REFRESH", "Match the display to the frame rate",
            "Ask the screen for 60 Hz or 120 Hz to match the frame rate (Android 11+, screens that support it).",
            listOf("" to "On", "0" to "Off"),
        ),
        Section("Modern graphics", "Off by default: they cost GPU time on a phone."),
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
            listOf("" to "Off", "1" to "On (experimental)"),
        ),
        Choice(
            "SSX3_LOD_BIAS", "Texture sharpness",
            "Mipmap bias for texture-pack replacements.",
            listOf("" to "Standard", "0.5" to "Soft", "-0.5" to "Sharp", "-1" to "Sharper"),
        ),
        Section("Texture packs", "HD texture packs (PCSX2 or ssx3-decomp format) are on the launcher's Texture packs screen."),
        Section("GPU driver", "Choose the driver itself on the launcher's GPU driver screen."),
        Text(
            "RUSTDROID_VK_DRIVER_ENV", "Mesa driver options",
            "For a custom (Turnip) driver only: NAME=value pairs separated by spaces, Mesa's FD_, TU_, IR3_ and MESA_ " +
                "variables, e.g. TU_DEBUG=sysmem or FD_DEV_FEATURES=enable_tp_ubwc_flag_hint=1.",
            "(none)",
        ),
        Section("Controls and screens", "Apply at the next game start."),
        Choice(
            "RUSTDROID_TOUCH", "Touch controls", "On-screen pad.",
            listOf("" to "Auto (hidden while a gamepad is used)", "on" to "Always", "off" to "Off"),
        ),
        Choice(
            "RUSTDROID_TOUCH_OPACITY", "Touch controls opacity", "",
            listOf("" to "50%", "30" to "30%", "40" to "40%", "60" to "60%", "80" to "80%", "100" to "100%"),
        ),
        Choice(
            "RUSTDROID_TOUCH_SCALE", "Touch controls size", "",
            listOf("" to "100%", "75" to "75%", "125" to "125%", "150" to "150%"),
        ),
        Choice(
            "RUSTDROID_FPS", "Show FPS",
            "Frame rate, 1% low and frame time of the main screen, with a small frame-time graph. " +
                "Second screen: shown there (AYN Thor), or top right without one.",
            listOf(
                "" to "Off", "top-left" to "Top left", "top-right" to "Top right",
                "bottom-left" to "Bottom left", "bottom-right" to "Bottom right", "companion" to "Second screen",
            ),
        ),
        Choice(
            "RUSTDROID_DUAL_SCREEN", "Second screen",
            "Use a second display (AYN Thor) for the touch pad and map.",
            listOf("" to "Auto", "off" to "Off"),
        ),
        Section("Race map", "The second screen (AYN Thor) during races. Buttons on the screen switch view, style and the touch pad."),
        Choice(
            "RUSTDROID_COMPANION", "Second screen in races",
            "The live race map (the touch pad in menus), or always the touch pad.",
            listOf("" to "Race map", "pad" to "Touch pad"),
        ),
        Choice(
            "RUSTDROID_MAP_VIEW", "Map view", "",
            listOf("" to "Whole course", "follow" to "Follow the player"),
        ),
        Choice(
            "RUSTDROID_MAP_STYLE", "Map style", "",
            listOf("" to "Smooth", "pixel" to "Pixel art"),
        ),
    )

    private lateinit var values: Map<String, String>
    private val texts = mutableMapOf<String, EditText>()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        migrate()
        values = SettingsFile.read(this)
        val pad = dp(20)
        val column = LinearLayout(this).apply {
            orientation = LinearLayout.VERTICAL
            setPadding(pad, pad, pad, pad)
        }
        column.addView(text(getString(R.string.settings), 28f, Color.WHITE, bold = true))
        val running = gameRunning()
        column.addView(
            text(
                if (running) {
                    "The game is running: changes apply when it is started again (remove it from Recents to quit it)."
                } else {
                    "Changes are saved at once and apply when the game starts."
                },
                14f, if (running) Color.rgb(0xFF, 0xCC, 0x80) else Color.rgb(0x9A, 0xA8, 0xB4),
            ).apply { setPadding(0, dp(4), 0, dp(8)) },
        )
        for (item in layout) {
            when (item) {
                is Section -> {
                    column.addView(text(item.title, 20f, Color.rgb(0x4F, 0xC3, 0xF7), bold = true).apply {
                        setPadding(0, dp(20), 0, dp(4))
                    })
                    item.note?.let { column.addView(text(it, 13f, Color.rgb(0x9A, 0xA8, 0xB4))) }
                }
                is Choice -> column.addView(choiceRow(item))
                is Text -> column.addView(textRow(item))
            }
        }
        column.addView(
            Button(this).apply {
                text = getString(R.string.reset_settings)
                setOnClickListener { reset() }
            },
            LinearLayout.LayoutParams(LinearLayout.LayoutParams.WRAP_CONTENT, LinearLayout.LayoutParams.WRAP_CONTENT).apply {
                topMargin = dp(24)
            },
        )
        column.addView(
            text("File: ${SettingsFile.file(this).path}", 12f, Color.rgb(0x70, 0x80, 0x8C)).apply {
                setPadding(0, dp(12), 0, 0)
                setTextIsSelectable(true)
            },
        )
        setContentView(ScrollView(this).apply { addView(column) })
    }

    override fun onPause() {
        super.onPause()
        for ((key, edit) in texts) save(key, edit.text.toString().trim())
    }

    private fun choiceRow(o: Choice): View {
        val box = rowBox(o)
        val spinner = Spinner(this)
        spinner.adapter = ArrayAdapter(this, android.R.layout.simple_spinner_item, o.choices.map { it.second }).apply {
            setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item)
        }
        val current = values[o.key].orEmpty()
        val index = o.choices.indexOfFirst { it.first == current }.let { if (it < 0) 0 else it }
        if (o.choices.none { it.first == current } && current.isNotEmpty()) {
            // A value set by hand that the list does not offer: keep it until changed.
            spinner.adapter = ArrayAdapter(
                this, android.R.layout.simple_spinner_item,
                o.choices.map { it.second } + "$current (custom)",
            ).apply { setDropDownViewResource(android.R.layout.simple_spinner_dropdown_item) }
            spinner.setSelection(o.choices.size, false)
        } else {
            spinner.setSelection(index, false)
        }
        spinner.tag = o.key
        spinner.onItemSelectedListener = object : AdapterView.OnItemSelectedListener {
            override fun onItemSelected(parent: AdapterView<*>?, view: View?, position: Int, id: Long) {
                if (position < o.choices.size) save(o.key, o.choices[position].first)
            }

            override fun onNothingSelected(parent: AdapterView<*>?) {}
        }
        box.addView(spinner)
        return box
    }

    private fun textRow(o: Text): View {
        val box = rowBox(o)
        val edit = EditText(this).apply {
            setText(values[o.key].orEmpty())
            hint = o.hint
            setSingleLine()
            inputType = InputType.TYPE_CLASS_TEXT or InputType.TYPE_TEXT_VARIATION_URI
            imeOptions = EditorInfo.IME_ACTION_DONE
            setTextColor(Color.WHITE)
            setHintTextColor(Color.rgb(0x70, 0x80, 0x8C))
            setOnEditorActionListener { v, _, _ ->
                save(o.key, v.text.toString().trim())
                false
            }
            tag = o.key
        }
        texts[o.key] = edit
        box.addView(edit)
        return box
    }

    private fun rowBox(o: Row) = LinearLayout(this).apply {
        orientation = LinearLayout.VERTICAL
        setPadding(0, dp(10), 0, dp(4))
        addView(text(o.label, 17f, Color.WHITE))
        if (o.help.isNotEmpty()) addView(text(o.help, 13f, Color.rgb(0x9A, 0xA8, 0xB4)))
    }

    private fun save(key: String, value: String) {
        val old = values[key].orEmpty()
        if (old == value) return
        try {
            SettingsFile.write(this, mapOf(key to value.ifEmpty { null }))
            values = SettingsFile.read(this)
        } catch (e: Exception) {
            Toast.makeText(this, "Cannot save the settings: ${e.message}", Toast.LENGTH_LONG).show()
        }
    }

    /**
     * The old "Game rate" row wrote `SSX3_TICK_HZ`; the frame rate row
     * (`RUSTDROID_FRAME_RATE`) now sets it, with the display. Move a value the
     * old row wrote, so the two cannot disagree.
     */
    private fun migrate() {
        val v = SettingsFile.read(this)
        val tick = v["SSX3_TICK_HZ"] ?: return
        if (v.containsKey("RUSTDROID_FRAME_RATE") || tick !in setOf("", "60", "120")) return
        try {
            SettingsFile.write(
                this,
                mapOf("RUSTDROID_FRAME_RATE" to tick.takeIf { it == "120" }, "SSX3_TICK_HZ" to null),
            )
        } catch (_: Exception) {
        }
    }

    private fun reset() {
        val keys = layout.filterIsInstance<Row>().map { it.key }
        SettingsFile.write(this, keys.associateWith { null })
        texts.clear()
        recreate()
    }

    private fun gameRunning(): Boolean {
        val am = getSystemService(ActivityManager::class.java) ?: return false
        return am.runningAppProcesses.orEmpty().any { it.processName == "$packageName:game" }
    }

    private fun text(s: String, sp: Float, color: Int, bold: Boolean = false) = TextView(this).apply {
        text = s
        setTextColor(color)
        setTextSize(TypedValue.COMPLEX_UNIT_SP, sp)
        if (bold) typeface = Typeface.DEFAULT_BOLD
    }

    private fun dp(v: Int) =
        TypedValue.applyDimension(TypedValue.COMPLEX_UNIT_DIP, v.toFloat(), resources.displayMetrics).toInt()
}
